//! The battery line in the top-right corner, read from /sys (what
//! hyprlock-status.sh battery printed): a glyph and the percentage.

use std::path::Path;

pub const POWER_SUPPLY_ROOT: &str = "/sys/class/power_supply";

/// 󰁺..󰁹 is Nerd Fonts' 10%..100% range.
const LEVELS: [&str; 10] = ["󰁺", "󰁻", "󰁼", "󰁽", "󰁾", "󰁿", "󰂀", "󰂁", "󰂂", "󰁹"];
const CHARGING: &str = "󰂄";
const ALERT: &str = "󰂃";
const ALERT_AT_OR_BELOW: u8 = 15;

pub fn line(capacity: u8, status: &str) -> String {
    let glyph = if status == "Charging" || status == "Full" {
        CHARGING
    } else if capacity <= ALERT_AT_OR_BELOW {
        ALERT
    } else {
        LEVELS[usize::from(capacity.saturating_sub(1) / 10).min(LEVELS.len() - 1)]
    };
    format!("{glyph}  {capacity}%")
}

/// The first `BAT*` under `root`, or `None` without a battery.
pub fn read(root: &Path) -> Option<String> {
    let mut batteries: Vec<_> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("BAT"))
        .map(|entry| entry.path())
        .collect();
    batteries.sort();
    let battery = batteries.first()?;
    let capacity = std::fs::read_to_string(battery.join("capacity"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let status = std::fs::read_to_string(battery.join("status")).unwrap_or_default();
    Some(line(capacity, status.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn charging_and_full_use_the_plug() {
        assert_eq!(line(40, "Charging"), "󰂄  40%");
        assert_eq!(line(100, "Full"), "󰂄  100%");
    }

    #[test]
    fn fifteen_or_less_is_the_alert_glyph() {
        assert_eq!(line(15, "Discharging"), "󰂃  15%");
        assert_eq!(line(3, "Discharging"), "󰂃  3%");
    }

    #[test]
    fn otherwise_one_glyph_per_ten_percent() {
        assert_eq!(line(16, "Discharging"), "󰁻  16%");
        assert_eq!(line(80, "Not charging"), "󰂁  80%");
        assert_eq!(line(100, "Discharging"), "󰁹  100%");
        assert_eq!(line(41, "Unknown"), "󰁾  41%");
    }

    #[test]
    fn reads_the_first_battery() {
        let root = std::env::temp_dir().join(format!("dots-lock-test-{}-battery", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("AC")).unwrap();
        fs::create_dir_all(root.join("BAT0")).unwrap();
        fs::write(root.join("BAT0/capacity"), "57\n").unwrap();
        fs::write(root.join("BAT0/status"), "Discharging\n").unwrap();
        assert_eq!(read(&root).as_deref(), Some("󰁿  57%"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn no_battery_is_nothing() {
        let root = std::env::temp_dir().join(format!("dots-lock-test-{}-nobattery", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("AC")).unwrap();
        assert_eq!(read(&root), None);
        assert_eq!(read(&root.join("missing")), None);
        fs::remove_dir_all(&root).unwrap();
    }
}
