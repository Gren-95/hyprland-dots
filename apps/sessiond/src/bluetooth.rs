//! Bluetooth audio recovery, as the `bt-audio-recover.sh` this daemon replaced did it.
//!
//! A headset can connect and still sit on the card profile "off" (seen with AirPods after a reconnect): the device
//! says connected, but PipeWire has no output for it. WirePlumber normally picks a profile on its own, so on every
//! card event this waits for it to settle and only then, if the card is still off, sets `a2dp-sink`.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::time::{Instant, sleep_until};

use crate::notify::{Notification, Notifier, Urgency};
use crate::retry;

/// How long after the last card event WirePlumber gets to pick a profile itself.
const SETTLE: Duration = Duration::from_secs(5);
const PROFILE: &str = "a2dp-sink";
const CARD_PREFIX: &str = "bluez_card.";

/// One card of `pactl --format=json list cards`, as far as this needs it.
#[derive(Deserialize)]
struct Card {
    name: String,
    active_profile: Option<String>,
    #[serde(default)]
    properties: HashMap<String, Value>,
}

/// The connected Bluetooth cards on the "off" profile, as (card name, description). A card without a description has
/// an empty one. Anything that is not the JSON of a card list has no such cards.
pub fn stuck_cards(json: &str) -> Vec<(String, String)> {
    let text = |card: &Card, property: &str| match card.properties.get(property) {
        Some(Value::String(value)) => value.clone(),
        _ => String::new(),
    };
    serde_json::from_str::<Vec<Card>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter(|card| card.name.starts_with(CARD_PREFIX))
        .filter(|card| card.active_profile.as_deref() == Some("off"))
        .filter(|card| text(card, "api.bluez5.connection") == "connected")
        .map(|card| {
            let description = text(&card, "device.description");
            (card.name, description)
        })
        .collect()
}

/// Whether a line of `pactl subscribe` says a card appeared or changed: `Event 'change' on card #423`.
fn is_card_event(line: &str) -> bool {
    let mut words = line.split_whitespace();
    matches!(
        (words.next(), words.next(), words.next(), words.next()),
        (Some("Event"), Some("'new'" | "'change'"), Some("on"), Some("card"))
    )
}

/// The notification for a card that was switched: the description names it, or the card name without one.
fn notification(card: &str, description: &str) -> Notification {
    let name = if description.is_empty() { card } else { description };
    Notification {
        urgency: Urgency::Low,
        key: "bt-audio-recover",
        icon: "bluetooth".to_owned(),
        title: "Bluetooth audio",
        body: format!("{name} had no audio profile, switched to A2DP"),
    }
}

/// Looks for stuck cards and sets the profile on each, saying so.
async fn recover(notifier: &Notifier) {
    let listed = Command::new("pactl")
        .args(["--format=json", "list", "cards"])
        .stdin(Stdio::null())
        .output()
        .await;
    let json = match listed {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout).into_owned(),
        Ok(output) => {
            eprintln!("dots-sessiond: pactl list cards failed ({})", output.status);
            return;
        }
        Err(error) => {
            eprintln!("dots-sessiond: cannot run pactl list cards: {error}");
            return;
        }
    };
    for (card, description) in stuck_cards(&json) {
        let set = Command::new("pactl")
            .args(["set-card-profile", &card, PROFILE])
            .stdin(Stdio::null())
            .status()
            .await;
        if !set.is_ok_and(|status| status.success()) {
            eprintln!("dots-sessiond: could not set {PROFILE} on {card}");
            continue;
        }
        if let Err(error) = notifier.send(&notification(&card, &description)).await {
            eprintln!("dots-sessiond: could not show the Bluetooth audio notification: {error}");
        }
    }
}

/// Listens to `pactl subscribe` until the sound server goes away. A check is due [`SETTLE`] after the last card event,
/// so a burst of events (connect, route and profile changes) causes one check after the last; one is due at the start
/// too, because a headset may already be stuck.
async fn listen(notifier: &Notifier) -> Result<(), String> {
    let mut child = Command::new("pactl")
        .arg("subscribe")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("cannot run pactl subscribe: {error}"))?;
    let stdout = child.stdout.take().ok_or("pactl subscribe has no output")?;
    let mut lines = BufReader::new(stdout).lines();
    let mut check_at = Some(Instant::now() + SETTLE);
    loop {
        tokio::select! {
            line = lines.next_line() => match line.map_err(|error| format!("cannot read pactl subscribe: {error}"))? {
                Some(line) if is_card_event(&line) => check_at = Some(Instant::now() + SETTLE),
                Some(_) => {}
                None => return Err("lost the sound server".to_owned()),
            },
            () = sleep_until(check_at.unwrap_or_else(Instant::now)), if check_at.is_some() => {
                check_at = None;
                recover(notifier).await;
            }
        }
    }
}

/// Moves a connected headset off the "off" profile whenever it ends up there, for ever: when the sound server goes
/// away this waits and listens again once it is back.
pub async fn watch(notifier: &Notifier) -> Result<(), String> {
    retry::forever("Bluetooth audio", retry::DELAY, || listen(notifier)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: &str = include_str!("../tests/fixtures/pactl-list-cards.json");

    #[test]
    fn the_stuck_cards_are_the_connected_bluetooth_cards_on_off() {
        assert_eq!(
            stuck_cards(CARDS),
            [
                ("bluez_card.00_11_22_33_44_55".to_owned(), "Example Headset".to_owned()),
                ("bluez_card.00_11_22_33_44_88".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn a_card_on_a_profile_is_not_stuck() {
        let cards = stuck_cards(CARDS);
        assert!(!cards.iter().any(|(name, _)| name == "bluez_card.00_11_22_33_44_66"));
    }

    #[test]
    fn a_card_that_is_not_connected_is_not_stuck() {
        let cards = stuck_cards(CARDS);
        assert!(!cards.iter().any(|(name, _)| name == "bluez_card.00_11_22_33_44_77"));
    }

    #[test]
    fn a_card_that_is_not_bluetooth_is_not_stuck() {
        let json =
            r#"[{"name":"alsa_card.pci","active_profile":"off","properties":{"api.bluez5.connection":"connected"}}]"#;
        assert_eq!(stuck_cards(json), []);
    }

    #[test]
    fn a_card_without_an_active_profile_is_not_stuck() {
        let json =
            r#"[{"name":"bluez_card.A","active_profile":null,"properties":{"api.bluez5.connection":"connected"}}]"#;
        assert_eq!(stuck_cards(json), []);
        let json = r#"[{"name":"bluez_card.A","properties":{"api.bluez5.connection":"connected"}}]"#;
        assert_eq!(stuck_cards(json), []);
    }

    #[test]
    fn a_card_without_properties_is_not_stuck() {
        assert_eq!(stuck_cards(r#"[{"name":"bluez_card.A","active_profile":"off"}]"#), []);
    }

    #[test]
    fn a_property_that_is_not_text_does_not_hide_the_other_cards() {
        let json = r#"[
            {"name":"bluez_card.A","active_profile":"off","properties":{"api.bluez5.connection":"connected","x":5,"y":null,"device.description":"Mine"}},
            {"name":"bluez_card.B","active_profile":"off","properties":{"api.bluez5.connection":"connected","device.description":7}}
        ]"#;
        assert_eq!(
            stuck_cards(json),
            [
                ("bluez_card.A".to_owned(), "Mine".to_owned()),
                ("bluez_card.B".to_owned(), String::new())
            ]
        );
    }

    #[test]
    fn something_that_is_no_card_list_has_no_stuck_cards() {
        for json in ["", "[]", "{}", "null", "not json", r#"[{"name":5}]"#, "[1,2]"] {
            assert_eq!(stuck_cards(json), [], "input {json:?}");
        }
    }

    #[test]
    fn a_new_or_changed_card_is_a_card_event() {
        assert!(is_card_event("Event 'new' on card #423"));
        assert!(is_card_event("Event 'change' on card #423"));
    }

    #[test]
    fn anything_else_is_no_card_event() {
        for line in [
            "Event 'remove' on card #423",
            "Event 'change' on sink #12",
            "Event 'new' on source-output #3",
            "Event 'change' on server",
            "",
            "change card",
            "Connection failure: Connection refused",
        ] {
            assert!(!is_card_event(line), "line {line:?}");
        }
    }

    #[test]
    fn the_notification_names_the_card_by_its_description() {
        assert_eq!(
            notification("bluez_card.A", "Example Headset"),
            Notification {
                urgency: Urgency::Low,
                key: "bt-audio-recover",
                icon: "bluetooth".to_owned(),
                title: "Bluetooth audio",
                body: "Example Headset had no audio profile, switched to A2DP".to_owned(),
            }
        );
    }

    #[test]
    fn the_notification_names_a_card_without_a_description_by_its_name() {
        assert_eq!(
            notification("bluez_card.A", "").body,
            "bluez_card.A had no audio profile, switched to A2DP"
        );
    }
}
