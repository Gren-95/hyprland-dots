//! The power profile policy, as the `power-auto.sh` this daemon replaced applied it: the profile for the charger, the
//! one for the battery, and power saver below a level. The settings are read on every decision so a change in the
//! settings app counts at once.

use std::fs;
use std::path::Path;

use zbus::Connection;
use zbus::fdo::PropertiesProxy;
use zbus::names::InterfaceName;
use zbus::proxy::CacheProperties;
use zbus::zvariant::Value;

use crate::notify::{Notification, Notifier, Urgency};
use crate::retry;
use crate::settings;
use crate::upower::{self, Device, DisplayDevice, Reading};

const PROFILES: [&str; 3] = ["performance", "balanced", "power-saver"];
const POWER_SAVER: &str = "power-saver";
const ON_AC_FILE: &str = "power-on-ac";
const ON_BATTERY_FILE: &str = "power-on-battery";
const SAVER_BELOW_FILE: &str = "power-saver-below";
const DEFAULT_ON_AC: &str = "performance";
const DEFAULT_ON_BATTERY: &str = "balanced";
const DEFAULT_SAVER_BELOW: u8 = 30;
/// The settings hold a percentage of two digits at most.
const MAX_SAVER_BELOW: u32 = 99;

/// The profile to be in: `on_ac` on the charger, `on_battery_profile` on the battery, and power saver on the battery
/// below `saver_below` percent (0 never).
pub fn profile<'a>(
    on_battery: bool,
    percent: u8,
    on_ac: &'a str,
    on_battery_profile: &'a str,
    saver_below: u8,
) -> &'a str {
    if !on_battery {
        on_ac
    } else if percent < saver_below {
        POWER_SAVER
    } else {
        on_battery_profile
    }
}

/// What the profile is called in the notification.
fn label(profile: &str) -> &str {
    match profile {
        "performance" => "Performance",
        "balanced" => "Balanced",
        "power-saver" => "Power Saver",
        other => other,
    }
}

/// The notification for a switch to `profile`.
pub fn notification(profile: &str) -> Notification {
    Notification {
        urgency: Urgency::Low,
        key: "power-profile".into(),
        icon: format!("power-profile-{profile}-symbolic"),
        title: "Power".into(),
        body: format!("Switched to {}", label(profile)),
    }
}

/// Whether game mode has the performance profile pinned: `dots-sessiond gamemode` writes "off", or "on <previous profile>".
fn game_mode_on(state: &str) -> bool {
    state.lines().next().and_then(|line| line.split(' ').next()) == Some("on")
}

/// The three settings of the policy.
#[derive(Debug, PartialEq, Eq)]
pub struct Policy {
    on_ac: &'static str,
    on_battery: &'static str,
    saver_below: u8,
}

impl Policy {
    pub fn read(settings_dir: &Path) -> Self {
        let saver_below = settings::int(
            settings_dir,
            SAVER_BELOW_FILE,
            u32::from(DEFAULT_SAVER_BELOW),
            MAX_SAVER_BELOW,
        );
        Self {
            on_ac: settings::choice(settings_dir, ON_AC_FILE, &PROFILES, DEFAULT_ON_AC),
            on_battery: settings::choice(settings_dir, ON_BATTERY_FILE, &PROFILES, DEFAULT_ON_BATTERY),
            saver_below: u8::try_from(saver_below).unwrap_or(DEFAULT_SAVER_BELOW),
        }
    }

    pub fn profile(&self, on_battery: bool, percent: u8) -> &'static str {
        profile(on_battery, percent, self.on_ac, self.on_battery, self.saver_below)
    }
}

/// Where power-profiles-daemon answers: 0.20 and newer under UPower's name, older ones (and the alias newer ones keep)
/// as `net.hadess.PowerProfiles`.
struct Endpoint {
    service: &'static str,
    path: &'static str,
    interface: &'static str,
}

const ENDPOINTS: [Endpoint; 2] = [
    Endpoint {
        service: "org.freedesktop.UPower.PowerProfiles",
        path: "/org/freedesktop/UPower/PowerProfiles",
        interface: "org.freedesktop.UPower.PowerProfiles",
    },
    Endpoint {
        service: "net.hadess.PowerProfiles",
        path: "/net/hadess/PowerProfiles",
        interface: "net.hadess.PowerProfiles",
    },
];

/// power-profiles-daemon's `ActiveProfile`, under whichever of its names answers.
pub struct ProfileDaemon {
    properties: PropertiesProxy<'static>,
    interface: InterfaceName<'static>,
}

impl ProfileDaemon {
    pub async fn connect(system: &Connection) -> Result<Self, String> {
        let mut failures = Vec::new();
        for endpoint in &ENDPOINTS {
            match Self::open(system, endpoint).await {
                Ok(daemon) => return Ok(daemon),
                Err(error) => failures.push(format!("{}: {error}", endpoint.service)),
            }
        }
        Err(format!(
            "power-profiles-daemon does not answer ({})",
            failures.join("; ")
        ))
    }

    async fn open(system: &Connection, endpoint: &Endpoint) -> zbus::Result<Self> {
        let daemon = Self {
            properties: PropertiesProxy::builder(system)
                .destination(endpoint.service)?
                .path(endpoint.path)?
                .cache_properties(CacheProperties::No)
                .build()
                .await?,
            interface: InterfaceName::from_static_str(endpoint.interface)?,
        };
        // Asking starts the daemon when D-Bus can activate it, and tells a name that answers from one that does not.
        daemon.active().await?;
        Ok(daemon)
    }

    pub async fn active(&self) -> zbus::Result<String> {
        let value = self.properties.get(self.interface.clone(), "ActiveProfile").await?;
        Ok(String::try_from(value)?)
    }

    pub async fn set_active(&self, profile: &str) -> zbus::Result<()> {
        Ok(self
            .properties
            .set(self.interface.clone(), "ActiveProfile", Value::from(profile))
            .await?)
    }
}

/// Whether the game mode state file under `runtime_dir` says on.
fn game_mode_pins_profile(runtime_dir: &Path) -> bool {
    fs::read_to_string(runtime_dir.join("gamemode")).is_ok_and(|state| game_mode_on(&state))
}

/// Everything the policy needs to be applied.
pub struct Power<'a> {
    pub system: &'a Connection,
    pub notifier: &'a Notifier,
    pub settings_dir: &'a Path,
    pub runtime_dir: &'a Path,
}

impl Power<'_> {
    /// Puts power-profiles-daemon on the profile the policy gives for `reading`, and says so when that is a switch.
    /// Game mode pins the performance profile and gets its way: `dots-sessiond gamemode` puts the old one back when it ends.
    async fn apply(&self, reading: &Reading) -> Result<(), String> {
        let policy = Policy::read(self.settings_dir);
        // A reading without a percentage is never below the saver level, as in the script.
        let percent = reading.percent_floor().unwrap_or(u8::MAX);
        let target = policy.profile(reading.on_battery(), percent);
        if game_mode_pins_profile(self.runtime_dir) {
            return Ok(());
        }
        let daemon = ProfileDaemon::connect(self.system).await?;
        let current = daemon
            .active()
            .await
            .map_err(|error| format!("cannot read the power profile: {error}"))?;
        if current == target {
            return Ok(());
        }
        daemon
            .set_active(target)
            .await
            .map_err(|error| format!("cannot switch to the {target} power profile: {error}"))?;
        if let Err(error) = self.notifier.send(&notification(target)).await {
            eprintln!("dots-sessiond: could not show the power profile notification: {error}");
        }
        Ok(())
    }

    /// `dots-sessiond power-once`: applies the policy now.
    pub async fn once(&self) -> Result<(), String> {
        let device = DisplayDevice::connect(self.system)
            .await
            .map_err(|error| format!("cannot reach UPower: {error}"))?;
        let reading = device
            .read()
            .await
            .map_err(|error| format!("cannot read the battery from UPower: {error}"))?;
        self.apply(&reading).await
    }

    /// Follows the policy, for ever: at the start and whenever UPower reports a change (the charger plugged in or out,
    /// the percentage moved). A profile that cannot be set is reported and tried again at the next change; when UPower
    /// cannot be connected to or read this waits and starts again.
    pub async fn watch(&self) -> Result<(), String> {
        retry::forever("power profile", retry::DELAY, || {
            upower::follow(
                || DisplayDevice::connect(self.system),
                |reading| async move {
                    if let Err(error) = self.apply(&reading).await {
                        eprintln!("dots-sessiond: {error}");
                    }
                },
            )
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::testing::Store;

    const AC: &str = "performance";
    const BATTERY: &str = "balanced";

    fn pick(on_battery: bool, percent: u8, saver_below: u8) -> &'static str {
        profile(on_battery, percent, AC, BATTERY, saver_below)
    }

    #[test]
    fn the_charger_gets_its_profile() {
        assert_eq!(pick(false, 80, 30), "performance");
    }

    #[test]
    fn the_charger_gets_its_profile_at_any_percentage() {
        assert_eq!(pick(false, 5, 30), "performance");
        assert_eq!(pick(false, 0, 99), "performance");
    }

    #[test]
    fn the_charger_profile_is_whatever_the_setting_says() {
        assert_eq!(profile(false, 80, "power-saver", "balanced", 30), "power-saver");
        assert_eq!(profile(false, 80, "balanced", "balanced", 30), "balanced");
    }

    #[test]
    fn the_battery_gets_its_profile_above_the_saver_level() {
        assert_eq!(pick(true, 80, 30), "balanced");
        assert_eq!(pick(true, 100, 30), "balanced");
    }

    #[test]
    fn the_battery_gets_its_profile_at_the_saver_level() {
        assert_eq!(pick(true, 30, 30), "balanced");
    }

    #[test]
    fn the_battery_gets_power_saver_below_the_saver_level() {
        assert_eq!(pick(true, 29, 30), "power-saver");
        assert_eq!(pick(true, 0, 30), "power-saver");
    }

    #[test]
    fn a_saver_level_of_zero_is_off() {
        assert_eq!(pick(true, 0, 0), "balanced");
        assert_eq!(pick(true, 1, 0), "balanced");
    }

    #[test]
    fn the_highest_saver_level_is_below_99() {
        assert_eq!(pick(true, 98, 99), "power-saver");
        assert_eq!(pick(true, 99, 99), "balanced");
    }

    #[test]
    fn power_saver_beats_a_performance_battery_profile_below_the_level() {
        assert_eq!(profile(true, 10, "performance", "performance", 30), "power-saver");
        assert_eq!(profile(true, 50, "performance", "performance", 30), "performance");
    }

    #[test]
    fn the_labels_are_the_ones_of_the_script() {
        assert_eq!(label("performance"), "Performance");
        assert_eq!(label("balanced"), "Balanced");
        assert_eq!(label("power-saver"), "Power Saver");
    }

    #[test]
    fn the_notification_is_a_low_one_that_names_the_profile() {
        assert_eq!(
            notification("power-saver"),
            Notification {
                urgency: Urgency::Low,
                key: "power-profile".into(),
                icon: "power-profile-power-saver-symbolic".to_owned(),
                title: "Power".into(),
                body: "Switched to Power Saver".to_owned(),
            }
        );
        assert_eq!(notification("performance").icon, "power-profile-performance-symbolic");
        assert_eq!(notification("balanced").body, "Switched to Balanced");
    }

    #[test]
    fn game_mode_is_on_when_the_state_starts_with_on() {
        assert!(game_mode_on("on balanced\n"));
        assert!(game_mode_on("on\n"));
        assert!(game_mode_on("on"));
    }

    #[test]
    fn game_mode_is_off_for_anything_else() {
        for state in ["off\n", "", "\n", "online\n", " on\n", "ON\n", "x on\n"] {
            assert!(!game_mode_on(state), "state {state:?}");
        }
    }

    #[test]
    fn game_mode_goes_by_the_first_line() {
        assert!(game_mode_on("on balanced\noff\n"));
        assert!(!game_mode_on("off\non\n"));
    }

    #[test]
    fn the_policy_is_performance_balanced_and_30_without_settings() {
        let store = Store::new();
        let policy = Policy::read(&store.0);
        assert_eq!(policy.profile(false, 50), "performance");
        assert_eq!(policy.profile(true, 50), "balanced");
        assert_eq!(policy.profile(true, 29), "power-saver");
        assert_eq!(policy.profile(true, 30), "balanced");
    }

    #[test]
    fn the_policy_comes_from_the_settings_store() {
        let store = Store::new();
        store.write("power-on-ac", "balanced\n");
        store.write("power-on-battery", "power-saver\n");
        store.write("power-saver-below", "50\n");
        let policy = Policy::read(&store.0);
        assert_eq!(policy.profile(false, 90), "balanced");
        assert_eq!(policy.profile(true, 90), "power-saver");
    }

    #[test]
    fn a_saver_level_from_the_store_is_used() {
        let store = Store::new();
        store.write("power-saver-below", "50\n");
        let policy = Policy::read(&store.0);
        assert_eq!(policy.profile(true, 49), "power-saver");
        assert_eq!(policy.profile(true, 50), "balanced");
    }

    #[test]
    fn a_setting_that_is_not_valid_is_its_default() {
        let store = Store::new();
        store.write("power-on-ac", "turbo\n");
        store.write("power-on-battery", "Balanced\n");
        store.write("power-saver-below", "100\n");
        assert_eq!(
            Policy::read(&store.0),
            Policy {
                on_ac: "performance",
                on_battery: "balanced",
                saver_below: 30
            }
        );
    }
}
