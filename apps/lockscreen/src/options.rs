//! The lock screen's options from the settings store
//! (~/.config/quickshell/settings/, one small file per setting), written by
//! the settings app's Power & lock › Lock screen tab. Read once per lock.
//! A missing or unreadable file means the default, as in
//! config/scripts/lib/settings.sh.

use std::path::{Path, PathBuf};

use iced::Color;

use crate::look;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// lock-fingerprint: off, the reader is never touched.
    pub fingerprint: bool,
    /// lock-shake: shake the password box on a failed attempt.
    pub shake: bool,
    /// lock-clock "12": 12-hour clock.
    pub twelve_hour: bool,
    /// lock-accent on: the shell's accent; off: orange.
    pub accent: Color,
    /// lock-show-media, lock-show-weather, lock-show-battery.
    pub show_media: bool,
    pub show_weather: bool,
    pub show_battery: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            fingerprint: true,
            shake: true,
            twelve_hour: false,
            accent: look::ACCENT,
            show_media: true,
            show_weather: true,
            show_battery: true,
        }
    }
}

/// `~/.config/quickshell/settings`.
pub fn store_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/quickshell/settings")
}

/// First line of a setting, trimmed; `None` when missing.
pub fn read(dir: &Path, file: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(file)).ok()?;
    Some(text.lines().next().unwrap_or("").trim().to_string())
}

fn switch(dir: &Path, file: &str, default: bool) -> bool {
    match read(dir, file).as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    }
}

fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn parse_hex(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

/// The shell's accent, resolved like the settings app's `style::accent`.
fn shell_accent(name: &str, auto_hex: &str) -> Color {
    match name {
        "blue" => rgb(0x4c9aff),
        "green" => rgb(0x2ee59d),
        "red" => rgb(0xff4d5e),
        "yellow" => rgb(0xffc531),
        "purple" => rgb(0xb57bff),
        "pink" => rgb(0xff6fb5),
        "teal" => rgb(0x2ee6d6),
        "slate" => rgb(0x94a3b8),
        "auto" => parse_hex(auto_hex).unwrap_or(look::ACCENT),
        _ => look::ACCENT,
    }
}

pub fn load(dir: &Path) -> Options {
    let defaults = Options::default();
    let accent = if switch(dir, "lock-accent", true) {
        shell_accent(
            &read(dir, "accent-primary").unwrap_or_default(),
            &read(dir, "accent-auto-hex").unwrap_or_default(),
        )
    } else {
        look::ACCENT
    };
    Options {
        fingerprint: switch(dir, "lock-fingerprint", defaults.fingerprint),
        shake: switch(dir, "lock-shake", defaults.shake),
        twelve_hour: read(dir, "lock-clock").as_deref() == Some("12"),
        accent,
        show_media: switch(dir, "lock-show-media", defaults.show_media),
        show_weather: switch(dir, "lock-show-weather", defaults.show_weather),
        show_battery: switch(dir, "lock-show-battery", defaults.show_battery),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("dots-lock-test-{}-opt-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn set(&self, file: &str, value: &str) {
            fs::write(self.0.join(file), value).unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_files_give_the_defaults() {
        let dir = Scratch::new("missing");
        assert_eq!(load(&dir.0), Options::default());
        assert_eq!(load(&dir.0.join("nowhere")), Options::default());
        let defaults = Options::default();
        assert!(defaults.fingerprint && defaults.shake && !defaults.twelve_hour);
        assert_eq!(defaults.accent, look::ACCENT);
    }

    #[test]
    fn switches_read_one_and_zero() {
        let dir = Scratch::new("switches");
        dir.set("lock-fingerprint", "0\n");
        dir.set("lock-shake", "0");
        dir.set("lock-clock", "12\n");
        let options = load(&dir.0);
        assert!(!options.fingerprint);
        assert!(!options.shake);
        assert!(options.twelve_hour);
    }

    #[test]
    fn garbage_keeps_the_default() {
        let dir = Scratch::new("garbage");
        dir.set("lock-fingerprint", "maybe");
        dir.set("lock-clock", "25");
        let options = load(&dir.0);
        assert!(options.fingerprint);
        assert!(!options.twelve_hour);
    }

    #[test]
    fn accent_follows_the_shell() {
        let dir = Scratch::new("accent");
        dir.set("accent-primary", "blue\n");
        assert_eq!(load(&dir.0).accent, Color::from_rgb8(0x4c, 0x9a, 0xff));
        dir.set("accent-primary", "auto");
        dir.set("accent-auto-hex", "#123456\n");
        assert_eq!(load(&dir.0).accent, Color::from_rgb8(0x12, 0x34, 0x56));
        dir.set("accent-auto-hex", "nonsense");
        assert_eq!(load(&dir.0).accent, look::ACCENT);
    }

    #[test]
    fn the_show_switches_default_on_and_read_zero_as_off() {
        let dir = Scratch::new("show");
        let options = load(&dir.0);
        assert!(options.show_media && options.show_weather && options.show_battery);
        dir.set("lock-show-media", "0");
        dir.set("lock-show-weather", "0\n");
        dir.set("lock-show-battery", "0");
        let options = load(&dir.0);
        assert!(!options.show_media && !options.show_weather && !options.show_battery);
    }

    #[test]
    fn accent_off_keeps_orange() {
        let dir = Scratch::new("accent-off");
        dir.set("accent-primary", "blue");
        dir.set("lock-accent", "0");
        assert_eq!(load(&dir.0).accent, look::ACCENT);
    }
}
