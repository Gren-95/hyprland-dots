//! UPower's display device over the system bus: the laptop's batteries as one device, with the percentage and state
//! the shell's battery icon shows. Every read goes to the bus afresh; `PropertiesChanged` says when to read again.

use zbus::Connection;
use zbus::fdo::{PropertiesChangedStream, PropertiesProxy};
use zbus::proxy::CacheProperties;

use crate::stream::next_item;

const SERVICE: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";

/// `State` of a UPower device while its battery gives power: "Discharging".
const STATE_DISCHARGING: u32 = 2;
/// `State` of a battery that is about to give power: "Pending discharge".
const STATE_PENDING_DISCHARGE: u32 = 6;

#[zbus::proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait DisplayDevice {
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

/// What UPower said about the display device at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub state: u32,
    pub percentage: f64,
}

impl Reading {
    /// Whether the battery is the power source right now. A battery that holds its charge at a threshold ("Not
    /// charging") is on external power, as is any state but "Discharging".
    pub fn discharging(&self) -> bool {
        self.state == STATE_DISCHARGING
    }

    /// Whether the laptop runs on its battery, or is about to: "Discharging" and "Pending discharge". The power profile
    /// follows this; the low-battery warning waits for [`discharging`](Self::discharging).
    pub fn on_battery(&self) -> bool {
        matches!(self.state, STATE_DISCHARGING | STATE_PENDING_DISCHARGE)
    }

    /// The percentage cut to a whole number, not rounded: "below 30" holds for 29.9, as for UPower's own tool, which
    /// the power profile policy was written against. `None` for a value that is no percentage.
    pub fn percent_floor(&self) -> Option<u8> {
        (0.0..=100.0)
            .contains(&self.percentage)
            .then_some(self.percentage as u8)
    }

    /// The percentage rounded to a whole number, as the shell shows it; `None` for a value that is no percentage.
    pub fn percent(&self) -> Option<u8> {
        // Not a clamp: a NaN or a value off the scale means UPower said something else than a percentage.
        (0.0..=100.0)
            .contains(&self.percentage)
            .then(|| self.percentage.round() as u8)
    }
}

/// What a watcher needs of the display device: a reading, and a wait for the next change. The test fakes have it too.
pub trait Device {
    /// A reading of the device now.
    async fn read(&self) -> zbus::Result<Reading>;

    /// Waits until UPower reports a change of the device.
    async fn changed(&mut self) -> zbus::Result<()>;
}

/// The display device, and the signals that tell when it changed.
pub struct DisplayDevice {
    proxy: DisplayDeviceProxy<'static>,
    changes: PropertiesChangedStream,
}

impl DisplayDevice {
    /// Subscribes to changes first, so a change after the first [`read`](Self::read) is never missed.
    pub async fn connect(system: &Connection) -> zbus::Result<Self> {
        let changes = PropertiesProxy::builder(system)
            .destination(SERVICE)?
            .path(DISPLAY_DEVICE)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .receive_properties_changed()
            .await?;
        let proxy = DisplayDeviceProxy::builder(system)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok(Self { proxy, changes })
    }
}

impl Device for DisplayDevice {
    async fn read(&self) -> zbus::Result<Reading> {
        Ok(Reading {
            state: self.proxy.state().await?,
            percentage: self.proxy.percentage().await?,
        })
    }

    /// An error when the signals stop: the bus is gone.
    async fn changed(&mut self) -> zbus::Result<()> {
        next_item(&mut self.changes)
            .await
            .map(drop)
            .ok_or_else(|| zbus::Error::Failure("the UPower signals ended".to_owned()))
    }
}

/// Gives `handle` a reading of the device now and after every change, until UPower cannot be connected to or read.
/// What the handler remembers between runs is the caller's: this ends, and the caller decides about starting again.
pub async fn follow<D, C, H, F>(connect: impl FnOnce() -> C, mut handle: H) -> zbus::Result<()>
where
    D: Device,
    C: Future<Output = zbus::Result<D>>,
    H: FnMut(Reading) -> F,
    F: Future<Output = ()>,
{
    let mut device = connect().await?;
    loop {
        handle(device.read().await?).await;
        device.changed().await?;
    }
}

/// A device that is not UPower, for tests.
#[cfg(test)]
pub mod testing {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{Device, Reading};

    /// Gives its readings in turn (an `Err` is a read that fails); once they are used up the device waits for a change
    /// that never comes, as UPower does when nothing happens.
    pub struct FakeDevice {
        readings: RefCell<VecDeque<zbus::Result<Reading>>>,
    }

    impl FakeDevice {
        pub fn new(readings: Vec<zbus::Result<Reading>>) -> Self {
            Self {
                readings: RefCell::new(readings.into()),
            }
        }
    }

    pub fn failure(text: &str) -> zbus::Error {
        zbus::Error::Failure(text.to_owned())
    }

    pub fn discharging(percent: f64) -> Reading {
        Reading {
            state: 2,
            percentage: percent,
        }
    }

    impl Device for FakeDevice {
        async fn read(&self) -> zbus::Result<Reading> {
            self.readings
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Err(failure("no more readings")))
        }

        async fn changed(&mut self) -> zbus::Result<()> {
            if self.readings.borrow().is_empty() {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use tokio::time::timeout;

    use super::testing::{FakeDevice, discharging, failure};
    use super::*;
    use crate::retry;

    fn reading(state: u32, percentage: f64) -> Reading {
        Reading { state, percentage }
    }

    #[test]
    fn only_the_discharging_state_is_discharging() {
        assert!(reading(2, 50.0).discharging());
        for state in [0, 1, 3, 4, 5, 6] {
            assert!(!reading(state, 50.0).discharging(), "state {state}");
        }
    }

    #[test]
    fn the_discharging_and_the_pending_discharge_states_are_on_battery() {
        assert!(reading(2, 50.0).on_battery());
        assert!(reading(6, 50.0).on_battery());
        for state in [0, 1, 3, 4, 5] {
            assert!(!reading(state, 50.0).on_battery(), "state {state}");
        }
    }

    #[test]
    fn the_percentage_is_cut_not_rounded_for_the_floor() {
        assert_eq!(reading(2, 29.9).percent_floor(), Some(29));
        assert_eq!(reading(2, 85.6).percent_floor(), Some(85));
        assert_eq!(reading(2, 30.0).percent_floor(), Some(30));
        assert_eq!(reading(2, 0.4).percent_floor(), Some(0));
        assert_eq!(reading(2, 100.0).percent_floor(), Some(100));
    }

    #[test]
    fn a_value_off_the_scale_has_no_floor() {
        for percentage in [-1.0, 100.5, f64::NAN, f64::INFINITY] {
            assert_eq!(reading(2, percentage).percent_floor(), None, "value {percentage}");
        }
    }

    #[test]
    fn the_percentage_is_rounded_to_a_whole_number() {
        assert_eq!(reading(2, 19.4).percent(), Some(19));
        assert_eq!(reading(2, 19.5).percent(), Some(20));
        assert_eq!(reading(2, 19.6).percent(), Some(20));
    }

    #[test]
    fn the_ends_of_the_scale_are_percentages() {
        assert_eq!(reading(2, 0.0).percent(), Some(0));
        assert_eq!(reading(2, 100.0).percent(), Some(100));
    }

    #[test]
    fn a_value_off_the_scale_is_no_percentage() {
        for percentage in [-1.0, 100.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(reading(2, percentage).percent(), None, "value {percentage}");
        }
    }

    #[tokio::test]
    async fn follow_gives_a_reading_at_the_start_and_after_each_change() {
        let seen = RefCell::new(Vec::new());
        let following = follow(
            || async {
                Ok(FakeDevice::new(vec![
                    Ok(discharging(50.0)),
                    Ok(discharging(49.0)),
                    Ok(discharging(48.0)),
                ]))
            },
            |reading| {
                seen.borrow_mut().push(reading.percentage);
                async {}
            },
        );
        assert!(
            timeout(Duration::from_millis(100), following).await.is_err(),
            "it waits for the next change"
        );
        assert_eq!(*seen.borrow(), [50.0, 49.0, 48.0]);
    }

    #[tokio::test]
    async fn follow_ends_with_the_error_of_a_reading_that_fails() {
        let seen = Cell::new(0);
        let outcome = follow(
            || async { Ok(FakeDevice::new(vec![Ok(discharging(50.0)), Err(failure("timed out"))])) },
            |_| {
                seen.set(seen.get() + 1);
                async {}
            },
        )
        .await;
        assert!(outcome.is_err());
        assert_eq!(seen.get(), 1);
    }

    #[tokio::test]
    async fn follow_ends_with_the_error_of_a_connection_that_fails() {
        let seen = Cell::new(0);
        let outcome = follow(
            || async { Err::<FakeDevice, _>(failure("no UPower")) },
            |_| {
                seen.set(seen.get() + 1);
                async {}
            },
        )
        .await;
        assert!(outcome.is_err());
        assert_eq!(seen.get(), 0);
    }

    #[tokio::test]
    async fn a_connection_or_a_read_that_fails_is_retried_and_the_task_does_not_end() {
        let attempts = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        let watching = retry::forever("battery", Duration::from_millis(10), || {
            follow(
                || {
                    let attempt = attempts.get() + 1;
                    attempts.set(attempt);
                    async move {
                        match attempt {
                            1 => Err(failure("UPower is restarting")),
                            2 => Ok(FakeDevice::new(vec![
                                Ok(discharging(50.0)),
                                Err(failure("call timed out")),
                            ])),
                            _ => Ok(FakeDevice::new(vec![Ok(discharging(40.0))])),
                        }
                    }
                },
                |reading| {
                    seen.borrow_mut().push(reading.percentage);
                    async {}
                },
            )
        });
        assert!(
            timeout(Duration::from_millis(300), watching).await.is_err(),
            "the task does not end"
        );
        assert_eq!(attempts.get(), 3);
        assert_eq!(*seen.borrow(), [50.0, 40.0]);
    }
}
