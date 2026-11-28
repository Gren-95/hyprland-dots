//! What this machine has, for settings that only mean something with a
//! piece of hardware (a battery, a lid, a backlight, a light sensor). Their
//! rows, the options inside a group and their search results show only
//! when the machine has it. The answer is read from sysfs again once it is
//! older than a few seconds, so hardware that comes or goes (a dots install
//! moved to a desktop, a sensor whose driver stopped) shows while the app
//! runs.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Pieces of hardware a setting can need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// A screen backlight (/sys/class/backlight).
    Backlight,
    /// A keyboard backlight LED.
    KbdBacklight,
    /// An ambient light sensor (iio illuminance), next to a screen backlight.
    LightSensor,
    /// An ambient light sensor next to a keyboard backlight.
    KbdLightSensor,
    /// A system battery (not a mouse's or a headset's).
    Battery,
    /// A lid switch.
    Lid,
    /// The onedrive client (a program, not hardware, but shown the same way).
    OneDriveClient,
}

/// Settings and the hardware they need. A setting not listed here needs
/// nothing.
pub const NEEDS: &[(&str, Need)] = &[
    ("auto-brightness", Need::LightSensor),
    ("auto-kbd-backlight", Need::KbdLightSensor),
    ("brightness-step", Need::Backlight),
    ("osd-brightness", Need::Backlight),
    ("osd-kb-backlight", Need::KbdBacklight),
    ("power-on-battery", Need::Battery),
    ("power-saver-below", Need::Battery),
    ("battery-critical-pct", Need::Battery),
    ("battery-low-pct", Need::Battery),
    ("battery-warn-pct", Need::Battery),
    ("battery-critical-action", Need::Battery),
    ("lock-show-battery", Need::Battery),
    ("idle-inhibit-power", Need::Battery),
    ("lid-close-action", Need::Lid),
    ("onedrive-folder", Need::OneDriveClient),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Hardware {
    pub backlight: bool,
    pub kbd_backlight: bool,
    pub light_sensor: bool,
    pub battery: bool,
    pub lid: bool,
    pub onedrive: bool,
}

impl Hardware {
    pub fn has(&self, need: Need) -> bool {
        match need {
            Need::Backlight => self.backlight,
            Need::KbdBacklight => self.kbd_backlight,
            Need::LightSensor => self.light_sensor && self.backlight,
            Need::KbdLightSensor => self.light_sensor && self.kbd_backlight,
            Need::Battery => self.battery,
            Need::Lid => self.lid,
            Need::OneDriveClient => self.onedrive,
        }
    }

    /// Read from sysfs and procfs.
    pub fn probe() -> Hardware {
        Hardware {
            backlight: entries("/sys/class/backlight").next().is_some(),
            kbd_backlight: entries("/sys/class/leds").any(|name| is_kbd_led(&name)),
            light_sensor: entries("/sys/bus/iio/devices")
                .any(|dev| entries(&format!("/sys/bus/iio/devices/{dev}")).any(|f| f.starts_with("in_illuminance"))),
            battery: entries("/sys/class/power_supply").any(|ps| {
                let dir = format!("/sys/class/power_supply/{ps}");
                read(&format!("{dir}/type")) == "Battery" && read(&format!("{dir}/scope")) != "Device"
            }),
            lid: entries("/proc/acpi/button/lid").next().is_some()
                || entries("/sys/class/input").any(|i| read(&format!("/sys/class/input/{i}/name")) == "Lid Switch"),
            onedrive: std::env::var_os("PATH")
                .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("onedrive").is_file())),
        }
    }
}

/// The LED names keyboard backlights get from their drivers
/// (dell::kbd_backlight, asus::kbd_backlight, tpacpi::kbd_backlight).
pub fn is_kbd_led(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("kbd_backlight") || name.contains("kbd-backlight") || name.contains("keyboard")
}

fn entries(dir: &str) -> impl Iterator<Item = String> {
    std::fs::read_dir(Path::new(dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

/// How long a reading is trusted.
const FRESH_FOR: Duration = Duration::from_secs(5);

static NOW: Mutex<Option<(Instant, Hardware)>> = Mutex::new(None);

/// The hardware now, read again when the last reading is old.
pub fn now() -> Hardware {
    let mut slot = NOW.lock().unwrap_or_else(|e| e.into_inner());
    match *slot {
        Some((at, hw)) if at.elapsed() < FRESH_FOR => hw,
        _ => {
            let hw = Hardware::probe();
            *slot = Some((Instant::now(), hw));
            hw
        }
    }
}

/// Whether this machine has what a setting needs.
pub fn has(file: &str) -> bool {
    NEEDS
        .iter()
        .find(|(f, _)| *f == file)
        .is_none_or(|(_, need)| now().has(*need))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_need_names_a_setting() {
        for (file, _) in NEEDS {
            assert!(
                crate::schema::all_settings().any(|s| s.files().iter().any(|(f, ..)| f == file)),
                "{file} is not a setting"
            );
        }
        assert!(has("night-temperature"));
    }

    #[test]
    fn a_light_sensor_needs_a_backlight() {
        let hw = Hardware {
            light_sensor: true,
            ..Hardware::default()
        };
        assert!(!hw.has(Need::LightSensor));
        assert!(is_kbd_led("dell::kbd_backlight") && !is_kbd_led("input3::capslock"));
    }
}
