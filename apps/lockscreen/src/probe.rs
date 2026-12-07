//! Small reads from /sys: is the screen dark, is Caps Lock on.

use std::fs;
use std::path::Path;

pub const BACKLIGHT_ROOT: &str = "/sys/class/backlight";
pub const LEDS_ROOT: &str = "/sys/class/leds";

/// Values of `<root>/*/<file>` that parse as integers.
fn readings(root: &Path, dir_filter: impl Fn(&str) -> bool, file: &str) -> Vec<u64> {
    let Ok(entries) = fs::read_dir(root) else {
        return vec![];
    };
    entries
        .flatten()
        .filter(|entry| dir_filter(&entry.file_name().to_string_lossy()))
        .filter_map(|entry| fs::read_to_string(entry.path().join(file)).ok())
        .filter_map(|text| text.trim().parse().ok())
        .collect()
}

/// True when every backlight reads 0 (a panel turned off by DPMS does);
/// a machine without a backlight counts as on.
pub fn screen_off(backlight_root: &Path) -> bool {
    let values = readings(backlight_root, |_| true, "actual_brightness");
    !values.is_empty() && values.iter().all(|&value| value == 0)
}

pub fn caps_lock_on(leds_root: &Path) -> bool {
    readings(leds_root, |name| name.ends_with("::capslock"), "brightness")
        .iter()
        .any(|&value| value != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// A scratch directory under the system temp dir, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("dots-lock-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn file(&self, rel: &str, content: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn all_zero_is_off() {
        let root = Scratch::new("all-zero");
        root.file("intel_backlight/actual_brightness", "0\n");
        root.file("acpi_video0/actual_brightness", "0\n");
        assert!(screen_off(&root.0));
    }

    #[test]
    fn any_lit_is_on() {
        let root = Scratch::new("any-lit");
        root.file("intel_backlight/actual_brightness", "96000\n");
        root.file("acpi_video0/actual_brightness", "0\n");
        assert!(!screen_off(&root.0));
    }

    #[test]
    fn no_backlight_is_on() {
        let root = Scratch::new("none");
        assert!(!screen_off(&root.0));
        assert!(!screen_off(&root.0.join("missing")));
    }

    #[test]
    fn unreadable_value_is_ignored() {
        let root = Scratch::new("unreadable");
        root.file("broken/actual_brightness", "abc\n");
        root.file("intel_backlight/actual_brightness", "0\n");
        assert!(screen_off(&root.0));
    }

    #[test]
    fn caps_on() {
        let root = Scratch::new("caps-on");
        root.file("input3::numlock/brightness", "1\n");
        root.file("input3::capslock/brightness", "1\n");
        assert!(caps_lock_on(&root.0));
    }

    #[test]
    fn caps_off() {
        let root = Scratch::new("caps-off");
        root.file("input3::numlock/brightness", "1\n");
        root.file("input3::capslock/brightness", "0\n");
        assert!(!caps_lock_on(&root.0));
        let empty = Scratch::new("caps-none");
        assert!(!caps_lock_on(&empty.0));
    }
}
