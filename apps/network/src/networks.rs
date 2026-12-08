//! Turns the access points NetworkManager sees into the rows of the Wi-Fi list.

use std::collections::HashMap;

use zbus::zvariant::OwnedObjectPath;

use crate::protocol::Network;

/// One access point as NetworkManager reports it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ap {
    pub ssid: Vec<u8>,
    pub strength: u8,
    pub secured: bool,
    /// `RsnFlags` and `WpaFlags`: the key management the access point offers.
    pub rsn_flags: u32,
    pub wpa_flags: u32,
    /// Where NetworkManager keeps the access point, and the Wi-Fi device that sees it. Set by whoever lists the
    /// access points of a device, since the access point's own properties do not say.
    pub path: OwnedObjectPath,
    pub device: OwnedObjectPath,
}

/// A saved Wi-Fi connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedWifi {
    pub ssid: Vec<u8>,
    pub uuid: String,
    /// `connection.timestamp`: when the connection last connected, in seconds since the epoch; 0 for never.
    pub timestamp: u64,
}

/// Some access points hide their name behind NUL bytes instead of an empty SSID.
pub fn is_hidden(ssid: &[u8]) -> bool {
    ssid.iter().all(|&byte| byte == 0)
}

/// The connection a row stands for among the saved ones of its SSID: the one that is up, else the one that
/// connected last, the smallest UUID among equals.
fn row_profile<'a>(profiles: &[&'a SavedWifi], active_uuid: Option<&str>) -> Option<&'a SavedWifi> {
    let active = active_uuid.and_then(|uuid| profiles.iter().find(|wifi| wifi.uuid == uuid));
    active
        .or_else(|| {
            profiles
                .iter()
                .min_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.uuid.cmp(&b.uuid)))
        })
        .copied()
}

/// One row per SSID, ordered for the flyout: the active network, then saved ones, then by signal, then by name.
///
/// A row's `saved` is the connection a click on it acts on. An SSID saved more than once gets the connection that
/// is up (`active_uuid`) on the active row, so that Disconnect and Forget reach it, and else the one that
/// connected last, the smallest UUID among equals.
pub fn build_networks(
    aps: &[Ap],
    saved: &[SavedWifi],
    active_ssid: Option<&[u8]>,
    active_uuid: Option<&str>,
) -> Vec<Network> {
    let mut strongest: HashMap<&[u8], &Ap> = HashMap::new();
    for ap in aps.iter().filter(|ap| !is_hidden(&ap.ssid)) {
        let best = strongest.entry(ap.ssid.as_slice()).or_insert(ap);
        if ap.strength > best.strength {
            *best = ap;
        }
    }

    let mut profiles: HashMap<&[u8], Vec<&SavedWifi>> = HashMap::new();
    for wifi in saved {
        profiles.entry(wifi.ssid.as_slice()).or_default().push(wifi);
    }

    let mut rows: Vec<(&[u8], Network)> = strongest
        .into_iter()
        .map(|(ssid, ap)| {
            let is_active = active_ssid == Some(ssid);
            let active_uuid = active_uuid.filter(|_| is_active);
            let network = Network {
                ssid: String::from_utf8_lossy(ssid).into_owned(),
                signal: ap.strength.min(100),
                secured: ap.secured,
                saved: profiles
                    .get(ssid)
                    .and_then(|profiles| row_profile(profiles, active_uuid))
                    .map(|wifi| wifi.uuid.clone()),
                active: is_active,
            };
            (ssid, network)
        })
        .collect();
    rows.sort_by(|(a_bytes, a), (b_bytes, b)| {
        b.active
            .cmp(&a.active)
            .then(b.saved.is_some().cmp(&a.saved.is_some()))
            .then(b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
            .then_with(|| a_bytes.cmp(b_bytes))
    });
    rows.into_iter().map(|(_, network)| network).collect()
}

/// The signal bars to draw, 0 to 3.
#[cfg_attr(not(test), expect(dead_code, reason = "the bar icon in a later task draws the bars"))]
pub fn signal_bucket(strength: u8) -> u8 {
    match strength {
        0..=24 => 0,
        25..=49 => 1,
        50..=74 => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ap(ssid: &[u8], strength: u8, secured: bool) -> Ap {
        Ap {
            ssid: ssid.to_vec(),
            strength,
            secured,
            ..Ap::default()
        }
    }

    fn saved_wifi(ssid: &[u8], uuid: &str, timestamp: u64) -> SavedWifi {
        SavedWifi {
            ssid: ssid.to_vec(),
            uuid: uuid.to_owned(),
            timestamp,
        }
    }

    fn names(networks: &[Network]) -> Vec<&str> {
        networks.iter().map(|n| n.ssid.as_str()).collect()
    }

    #[test]
    fn dedupes_by_ssid_keeping_strongest() {
        let aps = [
            ap(b"Home", 40, false),
            ap(b"Home", 80, true),
            ap(b"Home", 60, false),
            ap(b"Cafe", 50, true),
        ];
        let networks = build_networks(&aps, &[], None, None);
        assert_eq!(names(&networks), ["Home", "Cafe"]);
        assert_eq!((networks[0].signal, networks[0].secured), (80, true));
        assert_eq!((networks[1].signal, networks[1].secured), (50, true));
    }

    #[test]
    fn orders_active_saved_then_signal() {
        let aps = [
            ap(b"Weak", 20, true),
            ap(b"Strong", 90, true),
            ap(b"Saved", 30, true),
            ap(b"Active", 10, true),
            ap(b"alpha", 20, true),
        ];
        let saved = [saved_wifi(b"Saved", "u-saved", 0), saved_wifi(b"Active", "u-active", 0)];
        let networks = build_networks(&aps, &saved, Some(b"Active"), Some("u-active"));
        assert_eq!(names(&networks), ["Active", "Saved", "Strong", "alpha", "Weak"]);
        assert_eq!(networks[0].saved.as_deref(), Some("u-active"));
        assert!(networks[0].active);
        assert_eq!(networks[1].saved.as_deref(), Some("u-saved"));
        assert!(networks.iter().skip(1).all(|n| !n.active));
        assert!(networks.iter().skip(2).all(|n| n.saved.is_none()));
    }

    #[test]
    fn ssid_bytes_are_escaped_and_empty_skipped() {
        let aps = [
            ap(b"", 90, true),
            ap(&[0, 0, 0], 85, true),
            ap("Café".as_bytes(), 50, false),
            ap(b"bad\xFF", 40, true),
        ];
        let networks = build_networks(&aps, &[], None, None);
        assert_eq!(names(&networks), ["Café", "bad\u{FFFD}"]);
    }

    fn saved_of(networks: &[Network]) -> Option<&str> {
        networks[0].saved.as_deref()
    }

    #[test]
    fn the_smallest_uuid_wins_when_an_ssid_is_saved_twice_and_never_connected() {
        let aps = [ap(b"Home", 50, true)];
        let saved = [saved_wifi(b"Home", "b", 0), saved_wifi(b"Home", "a", 0)];
        assert_eq!(saved_of(&build_networks(&aps, &saved, None, None)), Some("a"));
    }

    #[test]
    fn an_inactive_row_carries_the_profile_that_connected_last() {
        let aps = [ap(b"Home", 50, true)];
        let saved = [
            saved_wifi(b"Home", "a", 10),
            saved_wifi(b"Home", "c", 300),
            saved_wifi(b"Home", "b", 200),
        ];
        assert_eq!(saved_of(&build_networks(&aps, &saved, None, None)), Some("c"));
        let never = [saved_wifi(b"Home", "a", 0), saved_wifi(b"Home", "b", 5)];
        assert_eq!(
            saved_of(&build_networks(&aps, &never, None, None)),
            Some("b"),
            "a profile that connected beats one that never did"
        );
        let tie = [saved_wifi(b"Home", "b", 7), saved_wifi(b"Home", "a", 7)];
        assert_eq!(saved_of(&build_networks(&aps, &tie, None, None)), Some("a"));
    }

    #[test]
    fn the_active_row_carries_the_active_connections_uuid() {
        let aps = [ap(b"Home", 50, true)];
        let saved = [saved_wifi(b"Home", "a", 100), saved_wifi(b"Home", "b", 50)];
        let networks = build_networks(&aps, &saved, Some(b"Home"), Some("b"));
        assert!(networks[0].active);
        assert_eq!(saved_of(&networks), Some("b"), "not the newer or smaller one");
    }

    #[test]
    fn an_active_uuid_that_is_no_saved_profile_of_the_ssid_is_ignored() {
        let aps = [ap(b"Home", 50, true)];
        let saved = [saved_wifi(b"Home", "a", 50), saved_wifi(b"Home", "b", 100)];
        for active_uuid in [None, Some("elsewhere")] {
            let networks = build_networks(&aps, &saved, Some(b"Home"), active_uuid);
            assert_eq!(saved_of(&networks), Some("b"), "{active_uuid:?}");
        }
        let other_ssid = [saved_wifi(b"Home", "a", 50), saved_wifi(b"Cafe", "b", 100)];
        let networks = build_networks(&aps, &other_ssid, Some(b"Home"), Some("b"));
        assert_eq!(
            saved_of(&networks),
            Some("a"),
            "the profile of another network is not this row's"
        );
    }

    #[test]
    fn the_active_uuid_is_for_the_active_row_only() {
        let aps = [ap(b"Home", 50, true), ap(b"Cafe", 40, true)];
        let saved = [
            saved_wifi(b"Home", "h1", 1),
            saved_wifi(b"Home", "h2", 2),
            saved_wifi(b"Cafe", "c1", 1),
            saved_wifi(b"Cafe", "c2", 2),
        ];
        let networks = build_networks(&aps, &saved, Some(b"Home"), Some("h1"));
        assert_eq!(names(&networks), ["Home", "Cafe"]);
        assert_eq!(networks[0].saved.as_deref(), Some("h1"));
        assert_eq!(networks[1].saved.as_deref(), Some("c2"));
    }

    #[test]
    fn signal_buckets() {
        let buckets: Vec<u8> = [0, 24, 25, 49, 50, 74, 75, 100]
            .into_iter()
            .map(signal_bucket)
            .collect();
        assert_eq!(buckets, [0, 0, 1, 1, 2, 2, 3, 3]);
    }
}
