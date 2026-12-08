//! The shell's settings store, read the way `config/scripts/lib/settings.sh` reads it.
//!
//! The store is one small file per setting in `~/.config/quickshell/settings/`; the settings app and the shell write
//! it. The value is the first line of the file. A setting that is missing, empty or not one of the values the reader
//! accepts is the reader's default, so a half-written or hand-edited file never stops the daemon.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// The store of the user whose home directory is `home`: `~/.config/quickshell/settings`.
pub fn store_of(home: &Path) -> PathBuf {
    home.join(".config/quickshell/settings")
}

/// The first line of the setting's file, without its line break; `None` when the file is missing, unreadable or its
/// first line is empty.
pub fn read(dir: &Path, file: &str) -> Option<String> {
    let mut line = String::new();
    BufReader::new(File::open(dir.join(file)).ok()?)
        .read_line(&mut line)
        .ok()?;
    if line.ends_with('\n') {
        line.pop();
    }
    (!line.is_empty()).then_some(line)
}

/// A whole number setting: only digits count, and a value above `max` is as invalid as text.
pub fn int(dir: &Path, file: &str, default: u32, max: u32) -> u32 {
    read(dir, file)
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse().ok())
        .filter(|&number| number <= max)
        .unwrap_or(default)
}

/// A setting that is one of `allowed`.
pub fn choice<'a>(dir: &Path, file: &str, allowed: &[&'a str], default: &'a str) -> &'a str {
    read(dir, file)
        .and_then(|value| allowed.iter().copied().find(|&option| option == value))
        .unwrap_or(default)
}

/// A settings store in a temporary folder, for tests.
#[cfg(test)]
pub mod testing {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh folder under the system temp dir, removed when dropped.
    pub struct Store(pub PathBuf);

    impl Store {
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "dots-sessiond-settings-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Store(path)
        }

        pub fn write(&self, file: &str, content: &str) {
            fs::write(self.0.join(file), content).unwrap();
        }
    }

    impl Drop for Store {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::settings::testing::Store;

    #[test]
    fn the_store_is_under_the_quickshell_config_of_the_home_directory() {
        assert_eq!(
            store_of(Path::new("/srv/person")),
            PathBuf::from("/srv/person/.config/quickshell/settings")
        );
    }

    #[test]
    fn read_gives_the_first_line_without_its_line_break() {
        let store = Store::new();
        store.write("battery-low-pct", "25\n");
        assert_eq!(read(&store.0, "battery-low-pct"), Some("25".to_owned()));
    }

    #[test]
    fn read_ignores_everything_after_the_first_line() {
        let store = Store::new();
        store.write("battery-low-pct", "25\n99\n");
        assert_eq!(read(&store.0, "battery-low-pct"), Some("25".to_owned()));
    }

    #[test]
    fn read_gives_a_last_line_that_has_no_line_break() {
        let store = Store::new();
        store.write("battery-low-pct", "25");
        assert_eq!(read(&store.0, "battery-low-pct"), Some("25".to_owned()));
    }

    #[test]
    fn read_keeps_the_spaces_of_the_line() {
        let store = Store::new();
        store.write("name", " a b \n");
        assert_eq!(read(&store.0, "name"), Some(" a b ".to_owned()));
    }

    #[test]
    fn read_gives_nothing_for_a_missing_file() {
        let store = Store::new();
        assert_eq!(read(&store.0, "battery-low-pct"), None);
    }

    #[test]
    fn read_gives_nothing_for_a_missing_folder() {
        assert_eq!(read(Path::new("/nonexistent/dots-sessiond"), "battery-low-pct"), None);
    }

    #[test]
    fn read_gives_nothing_for_an_empty_file() {
        let store = Store::new();
        store.write("battery-low-pct", "");
        assert_eq!(read(&store.0, "battery-low-pct"), None);
    }

    #[test]
    fn read_gives_nothing_for_an_empty_first_line() {
        let store = Store::new();
        store.write("battery-low-pct", "\n25\n");
        assert_eq!(read(&store.0, "battery-low-pct"), None);
    }

    #[test]
    fn read_gives_nothing_for_a_folder() {
        let store = Store::new();
        fs::create_dir(store.0.join("battery-low-pct")).unwrap();
        assert_eq!(read(&store.0, "battery-low-pct"), None);
    }

    #[test]
    fn read_gives_nothing_for_text_that_is_not_utf8() {
        let store = Store::new();
        fs::write(store.0.join("battery-low-pct"), [0xff, 0xfe, b'\n']).unwrap();
        assert_eq!(read(&store.0, "battery-low-pct"), None);
    }

    #[test]
    fn int_reads_a_number() {
        let store = Store::new();
        store.write("battery-low-pct", "35\n");
        assert_eq!(int(&store.0, "battery-low-pct", 20, 99), 35);
    }

    #[test]
    fn int_accepts_zero_and_the_maximum() {
        let store = Store::new();
        store.write("a", "0\n");
        store.write("b", "99\n");
        assert_eq!(int(&store.0, "a", 30, 99), 0);
        assert_eq!(int(&store.0, "b", 30, 99), 99);
    }

    #[test]
    fn int_is_the_default_above_the_maximum() {
        let store = Store::new();
        store.write("battery-low-pct", "100\n");
        assert_eq!(int(&store.0, "battery-low-pct", 20, 99), 20);
    }

    #[test]
    fn int_is_the_default_for_a_missing_file() {
        let store = Store::new();
        assert_eq!(int(&store.0, "battery-low-pct", 20, 99), 20);
    }

    #[test]
    fn int_is_the_default_for_anything_but_digits() {
        let store = Store::new();
        for (index, value) in ["abc", "-5", "+5", "2.5", "2,5", " 25", "25 ", "2 5", "0x10", "٣"]
            .iter()
            .enumerate()
        {
            let file = format!("setting-{index}");
            store.write(&file, value);
            assert_eq!(int(&store.0, &file, 20, 99), 20, "value {value:?}");
        }
    }

    #[test]
    fn int_is_the_default_for_a_number_too_big_for_u32() {
        let store = Store::new();
        store.write("battery-low-pct", "99999999999999999999\n");
        assert_eq!(int(&store.0, "battery-low-pct", 20, u32::MAX), 20);
    }

    #[test]
    fn choice_reads_an_allowed_value() {
        let store = Store::new();
        store.write("power-on-ac", "balanced\n");
        let allowed = ["performance", "balanced", "power-saver"];
        assert_eq!(choice(&store.0, "power-on-ac", &allowed, "performance"), "balanced");
    }

    #[test]
    fn choice_is_the_default_for_a_value_that_is_not_allowed() {
        let store = Store::new();
        let allowed = ["performance", "balanced", "power-saver"];
        for (index, value) in ["turbo", "Balanced", "balanced ", "bal", "balanced-extra"]
            .iter()
            .enumerate()
        {
            let file = format!("setting-{index}");
            store.write(&file, value);
            assert_eq!(
                choice(&store.0, &file, &allowed, "performance"),
                "performance",
                "value {value:?}"
            );
        }
    }

    #[test]
    fn choice_is_the_default_for_a_missing_file() {
        let store = Store::new();
        let allowed = ["performance", "balanced", "power-saver"];
        assert_eq!(choice(&store.0, "power-on-ac", &allowed, "performance"), "performance");
    }
}
