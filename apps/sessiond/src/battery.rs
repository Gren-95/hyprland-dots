//! Low-battery warnings, as the `battery-notify.sh` this daemon replaced gave them: one at the low level and one at the
//! critical level for every time the battery is run down, and the latches reset once the laptop is not discharging.

use std::cell::RefCell;
use std::path::Path;

use zbus::Connection;

use crate::notify::{Notification, Notifier, Urgency};
use crate::retry;
use crate::settings;
use crate::upower::{self, DisplayDevice, Reading};

const LOW_FILE: &str = "battery-low-pct";
const CRITICAL_FILE: &str = "battery-warn-pct";
const DEFAULT_LOW: u8 = 20;
const DEFAULT_CRITICAL: u8 = 10;
/// The settings hold a percentage of two digits at most.
const MAX_LEVEL: u32 = 99;

/// A warning to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Warning {
    Low,
    Critical,
}

/// Which warnings were given since the battery last was not discharging.
#[derive(Debug, Default)]
pub struct Warner {
    low_given: bool,
    critical_given: bool,
}

impl Warner {
    /// What to warn about now, if anything. `low` and `critical` are the levels in percent, read afresh by the caller
    /// each time so a change in the settings app counts at once.
    ///
    /// Critical wins when the percentage is at both levels, and it covers the low warning: a battery that fell past
    /// both at once gets the critical warning, not a low one after it that would take its place on screen.
    pub fn update(&mut self, discharging: bool, percent: u8, low: u8, critical: u8) -> Option<Warning> {
        if !discharging {
            *self = Self::default();
            return None;
        }
        if percent <= critical && !self.critical_given {
            self.critical_given = true;
            self.low_given = true;
            Some(Warning::Critical)
        } else if percent <= low && !self.low_given {
            self.low_given = true;
            Some(Warning::Low)
        } else {
            None
        }
    }
}

/// The notification for a warning at `percent`; "Battery Low" and "Battery Critical" are the titles that
/// `Notifications.qml` recognises and clears once power is back.
pub fn notification(warning: Warning, percent: u8) -> Notification {
    match warning {
        Warning::Low => Notification {
            urgency: Urgency::Normal,
            key: "battery".into(),
            icon: "battery-low".to_owned(),
            title: "Battery Low".into(),
            body: format!("{percent}% remaining"),
        },
        Warning::Critical => Notification {
            urgency: Urgency::Critical,
            key: "battery".into(),
            icon: "battery-caution".to_owned(),
            title: "Battery Critical".into(),
            body: format!("{percent}% remaining — plug in now!"),
        },
    }
}

/// The low and the critical level from the settings store, read afresh.
fn levels(settings_dir: &Path) -> (u8, u8) {
    let level = |file, default| {
        let value = settings::int(settings_dir, file, u32::from(default), MAX_LEVEL);
        u8::try_from(value).unwrap_or(default)
    };
    (level(LOW_FILE, DEFAULT_LOW), level(CRITICAL_FILE, DEFAULT_CRITICAL))
}

/// The warning to show for `reading`, if one is due. The levels are read afresh.
fn due(warner: &RefCell<Warner>, reading: &Reading, settings_dir: &Path) -> Option<Notification> {
    let percent = reading.percent()?;
    let (low, critical) = levels(settings_dir);
    let warning = warner
        .borrow_mut()
        .update(reading.discharging(), percent, low, critical)?;
    Some(notification(warning, percent))
}

/// Warns when the battery runs down, for ever: when UPower cannot be connected to or read (it restarts, a call times
/// out around a resume) this waits and starts again. The first reading is taken at once, so a daemon that starts on a
/// nearly empty battery warns without waiting for the next change; what was warned about is kept across the restarts,
/// so a restart does not warn again.
pub async fn watch(system: &Connection, notifier: &Notifier, settings_dir: &Path) -> Result<(), String> {
    let warner = RefCell::new(Warner::default());
    let warner = &warner;
    retry::forever("battery", retry::DELAY, || {
        upower::follow(
            || DisplayDevice::connect(system),
            |reading| async move {
                if let Some(warning) = due(warner, &reading, settings_dir)
                    && let Err(error) = notifier.send(&warning).await
                {
                    eprintln!("dots-sessiond: could not show the battery warning: {error}");
                }
            },
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::testing::Store;

    const LOW: u8 = 20;
    const CRITICAL: u8 = 10;

    fn update(warner: &mut Warner, discharging: bool, percent: u8) -> Option<Warning> {
        warner.update(discharging, percent, LOW, CRITICAL)
    }

    #[test]
    fn no_warning_above_the_low_level() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 21), None);
        assert_eq!(update(&mut warner, true, 100), None);
    }

    #[test]
    fn warns_low_at_the_low_level() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 20), Some(Warning::Low));
    }

    #[test]
    fn warns_low_once_while_the_percentage_falls() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 20), Some(Warning::Low));
        assert_eq!(update(&mut warner, true, 19), None);
        assert_eq!(update(&mut warner, true, 18), None);
    }

    #[test]
    fn does_not_warn_again_when_the_percentage_rises_and_falls_again() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 20), Some(Warning::Low));
        assert_eq!(update(&mut warner, true, 21), None);
        assert_eq!(update(&mut warner, true, 20), None);
    }

    #[test]
    fn warns_critical_after_low() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 20), Some(Warning::Low));
        assert_eq!(update(&mut warner, true, 11), None);
        assert_eq!(update(&mut warner, true, 10), Some(Warning::Critical));
    }

    #[test]
    fn warns_critical_once() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 10), Some(Warning::Critical));
        assert_eq!(update(&mut warner, true, 9), None);
        assert_eq!(update(&mut warner, true, 1), None);
    }

    #[test]
    fn warns_critical_first_when_the_percentage_drops_past_both_levels() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 25), None);
        assert_eq!(update(&mut warner, true, 8), Some(Warning::Critical));
    }

    #[test]
    fn does_not_warn_low_after_the_critical_warning_that_covered_it() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 8), Some(Warning::Critical));
        assert_eq!(update(&mut warner, true, 7), None);
        assert_eq!(update(&mut warner, true, 12), None);
    }

    #[test]
    fn a_start_below_both_levels_warns_critical_only() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 5), Some(Warning::Critical));
        assert_eq!(update(&mut warner, true, 4), None);
    }

    #[test]
    fn never_warns_while_not_discharging() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, false, 5), None);
        assert_eq!(update(&mut warner, false, 1), None);
    }

    #[test]
    fn warns_again_after_charging() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 10), Some(Warning::Critical));
        assert_eq!(update(&mut warner, false, 11), None);
        assert_eq!(update(&mut warner, true, 20), Some(Warning::Low));
        assert_eq!(update(&mut warner, true, 10), Some(Warning::Critical));
    }

    #[test]
    fn a_charger_plugged_in_for_one_reading_resets_the_latches() {
        let mut warner = Warner::default();
        assert_eq!(update(&mut warner, true, 19), Some(Warning::Low));
        assert_eq!(update(&mut warner, false, 19), None);
        assert_eq!(update(&mut warner, true, 19), Some(Warning::Low));
    }

    #[test]
    fn follows_the_levels_it_is_given_each_time() {
        let mut warner = Warner::default();
        assert_eq!(warner.update(true, 30, 20, 10), None);
        assert_eq!(warner.update(true, 30, 35, 10), Some(Warning::Low));
    }

    #[test]
    fn a_critical_level_above_the_low_level_warns_critical_only() {
        let mut warner = Warner::default();
        assert_eq!(warner.update(true, 15, 10, 20), Some(Warning::Critical));
        assert_eq!(warner.update(true, 9, 10, 20), None);
    }

    #[test]
    fn the_low_notification_is_a_normal_one_with_the_percentage() {
        assert_eq!(
            notification(Warning::Low, 19),
            Notification {
                urgency: Urgency::Normal,
                key: "battery".into(),
                icon: "battery-low".to_owned(),
                title: "Battery Low".into(),
                body: "19% remaining".to_owned(),
            }
        );
    }

    #[test]
    fn the_critical_notification_is_a_critical_one_that_says_to_plug_in() {
        assert_eq!(
            notification(Warning::Critical, 8),
            Notification {
                urgency: Urgency::Critical,
                key: "battery".into(),
                icon: "battery-caution".to_owned(),
                title: "Battery Critical".into(),
                body: "8% remaining — plug in now!".to_owned(),
            }
        );
    }

    #[test]
    fn the_levels_are_20_and_10_without_settings() {
        let store = Store::new();
        assert_eq!(levels(&store.0), (20, 10));
    }

    #[test]
    fn the_levels_come_from_the_settings_store() {
        let store = Store::new();
        store.write("battery-low-pct", "35\n");
        store.write("battery-warn-pct", "12\n");
        assert_eq!(levels(&store.0), (35, 12));
    }

    #[test]
    fn a_level_that_is_no_percentage_is_its_default() {
        let store = Store::new();
        store.write("battery-low-pct", "abc\n");
        store.write("battery-warn-pct", "100\n");
        assert_eq!(levels(&store.0), (20, 10));
    }

    fn reading(state: u32, percentage: f64) -> Reading {
        Reading { state, percentage }
    }

    #[test]
    fn a_reading_on_battery_below_the_low_level_is_due_once() {
        let store = Store::new();
        let warner = RefCell::new(Warner::default());
        let low = due(&warner, &reading(2, 19.6), &store.0).expect("a warning is due");
        assert_eq!(low, notification(Warning::Low, 20));
        assert_eq!(due(&warner, &reading(2, 19.0), &store.0), None);
    }

    #[test]
    fn the_levels_of_the_store_decide() {
        let store = Store::new();
        store.write("battery-low-pct", "50\n");
        let warner = RefCell::new(Warner::default());
        assert_eq!(
            due(&warner, &reading(2, 49.0), &store.0),
            Some(notification(Warning::Low, 49))
        );
    }

    #[test]
    fn a_reading_that_is_no_percentage_warns_of_nothing() {
        let store = Store::new();
        let warner = RefCell::new(Warner::default());
        assert_eq!(due(&warner, &reading(2, f64::NAN), &store.0), None);
    }

    #[test]
    fn a_reading_off_battery_arms_the_warnings_again() {
        let store = Store::new();
        let warner = RefCell::new(Warner::default());
        assert!(due(&warner, &reading(2, 15.0), &store.0).is_some());
        assert_eq!(due(&warner, &reading(1, 15.0), &store.0), None);
        assert!(due(&warner, &reading(2, 15.0), &store.0).is_some());
    }

    #[tokio::test]
    async fn a_restart_after_a_failing_read_does_not_warn_again() {
        use std::cell::Cell;
        use std::time::Duration;

        use crate::upower::testing::{FakeDevice, discharging, failure};

        let store = Store::new();
        let warner = RefCell::new(Warner::default());
        let shown = RefCell::new(Vec::new());
        let attempts = Cell::new(0);
        let watching = retry::forever("battery", Duration::from_millis(10), || {
            upower::follow(
                || {
                    attempts.set(attempts.get() + 1);
                    let readings = if attempts.get() == 1 {
                        vec![Ok(discharging(15.0)), Err(failure("call timed out"))]
                    } else {
                        vec![Ok(discharging(15.0)), Ok(discharging(5.0))]
                    };
                    async { Ok(FakeDevice::new(readings)) }
                },
                |reading| {
                    if let Some(warning) = due(&warner, &reading, &store.0) {
                        shown.borrow_mut().push(warning.title);
                    }
                    async {}
                },
            )
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(300), watching)
                .await
                .is_err(),
            "the task does not end"
        );
        assert_eq!(attempts.get(), 2);
        assert_eq!(*shown.borrow(), ["Battery Low", "Battery Critical"]);
    }
}
