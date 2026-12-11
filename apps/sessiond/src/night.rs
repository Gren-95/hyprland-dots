//! `dots-sessiond night`: night light through hyprsunset, as `night.sh` did it. The settings app's Displays panel
//! sets the colour temperature and an optional from/to schedule; with a schedule hyprsunset runs with profiles written
//! to `~/.config/hypr/hyprsunset.conf`, so the colour changes by itself at those times.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::notify::{Notification, Notifier, Urgency};
use crate::settings;
use crate::sync::quiet;

pub const DEFAULT_TEMPERATURE: u32 = 4000;
const DEFAULT_FROM: &str = "21:00";
const DEFAULT_TO: &str = "07:00";
const PROGRAM: &str = "hyprsunset";
const NOTIFY_MS: i32 = 2000;
const MISSING_MS: i32 = 4000;
/// Time for a stopped hyprsunset to hand the gamma back before a new one starts.
const HANDOVER: Duration = Duration::from_millis(300);

/// `night-temperature`: 1000 to 99999 K, written without a leading zero, as night.sh accepted it.
pub fn temperature(setting: Option<&str>) -> u32 {
    setting
        .filter(|value| (4..=5).contains(&value.len()) && !value.starts_with('0'))
        .filter(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_TEMPERATURE)
}

/// A `night-from` / `night-to` time, `H:MM` or `HH:MM` up to 23:59; else `default`.
pub fn time(setting: Option<&str>, default: &str) -> String {
    let valid = |value: &str| {
        let Some((hours, minutes)) = value.split_once(':') else {
            return false;
        };
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        digits(hours)
            && hours.len() <= 2
            && hours.parse::<u8>().is_ok_and(|hour| hour <= 23)
            && digits(minutes)
            && minutes.len() == 2
            && minutes.parse::<u8>().is_ok_and(|minute| minute <= 59)
    };
    setting.filter(|value| valid(value)).unwrap_or(default).to_owned()
}

/// hyprsunset's profiles for a schedule: the warm colour from `from`, the normal one from `to`.
pub fn profiles(from: &str, to: &str, temperature: u32) -> String {
    format!(
        "# Written by dots-sessiond night from the night light settings; gitignored.\nprofile {{\n    time = {to}\n    \
         identity = true\n}}\n\nprofile {{\n    time = {from}\n    temperature = {temperature}\n}}\n"
    )
}

/// The night light settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Light {
    pub temperature: u32,
    pub from: String,
    pub to: String,
    pub scheduled: bool,
}

impl Light {
    pub fn read(settings_dir: &Path) -> Self {
        let read = |file: &str| settings::read(settings_dir, file);
        Self {
            temperature: temperature(read("night-temperature").as_deref()),
            from: time(read("night-from").as_deref(), DEFAULT_FROM),
            to: time(read("night-to").as_deref(), DEFAULT_TO),
            scheduled: read("night-schedule").as_deref() == Some("1"),
        }
    }

    pub fn on_message(&self) -> String {
        if self.scheduled {
            format!("On from {} to {} ({}K)", self.from, self.to, self.temperature)
        } else {
            format!("On ({}K)", self.temperature)
        }
    }
}

/// Whether a hyprsunset process runs.
pub fn is_on() -> bool {
    std::fs::read_dir("/proc").is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            std::fs::read_to_string(entry.path().join("comm")).is_ok_and(|name| name.trim_end() == PROGRAM)
        })
    })
}

pub fn installed() -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(PROGRAM).is_file()))
}

/// The night light of a session.
pub struct Night<'a> {
    pub notifier: &'a Notifier,
    pub settings_dir: &'a Path,
    pub hypr_dir: PathBuf,
}

impl Night<'_> {
    async fn notify(&self, urgency: Urgency, icon: &str, body: String, timeout_ms: i32) {
        let notification = Notification {
            urgency,
            key: "night".into(),
            icon: icon.to_owned(),
            title: "Night light".into(),
            body,
        };
        if let Err(error) = self.notifier.send_for(&notification, timeout_ms).await {
            eprintln!("dots-sessiond: could not show the night light notification: {error}");
        }
    }

    /// Starts hyprsunset in its own process group, so it outlives this command.
    fn start(&self, light: &Light) -> Result<(), String> {
        let mut command = tokio::process::Command::new(PROGRAM);
        if light.scheduled {
            let file = self.hypr_dir.join("hyprsunset.conf");
            let text = profiles(&light.from, &light.to, light.temperature);
            std::fs::write(&file, text).map_err(|error| format!("cannot write {}: {error}", file.display()))?;
        } else {
            command.args(["-t", &light.temperature.to_string()]);
        }
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
            .map_err(|error| format!("cannot start {PROGRAM}: {error}"))
    }

    async fn stop() {
        quiet("pkill", &["-x", PROGRAM]).await;
    }

    pub async fn on(&self) -> Result<(), String> {
        if is_on() {
            return Ok(());
        }
        let light = Light::read(self.settings_dir);
        self.start(&light)?;
        self.notify(Urgency::Low, "weather-clear-night", light.on_message(), NOTIFY_MS)
            .await;
        Ok(())
    }

    pub async fn off(&self) {
        if is_on() {
            Self::stop().await;
            self.notify(Urgency::Low, "weather-clear", "Off".to_owned(), NOTIFY_MS)
                .await;
        }
    }

    /// `night <command>` other than status.
    pub async fn command(&self, command: &str) -> Result<(), String> {
        if !installed() {
            if !matches!(command, "resume" | "apply") {
                let body = format!("{PROGRAM} is not installed");
                self.notify(Urgency::Normal, "dialog-warning", body, MISSING_MS).await;
            }
            return Ok(());
        }
        let light = Light::read(self.settings_dir);
        match command {
            "toggle" if is_on() => self.off().await,
            "toggle" | "on" => self.on().await?,
            "off" => self.off().await,
            // At login (restart.sh): a scheduled night light starts, quietly.
            "resume" if light.scheduled && !is_on() => self.start(&light)?,
            // After a night-* setting changed: a running one starts again with it.
            "apply" if is_on() => {
                Self::stop().await;
                tokio::time::sleep(HANDOVER).await;
                self.start(&light)?;
            }
            "apply" if light.scheduled => self.start(&light)?,
            _ => {}
        }
        Ok(())
    }
}

pub const USAGE: &str = "usage: dots-sessiond night {toggle|on|off|status|resume|apply}";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_temperature_is_four_or_five_digits() {
        assert_eq!(temperature(Some("3500")), 3500);
        assert_eq!(temperature(Some("12000")), 12000);
        assert_eq!(temperature(Some("0400")), DEFAULT_TEMPERATURE);
        assert_eq!(temperature(Some("999")), DEFAULT_TEMPERATURE);
        assert_eq!(temperature(Some("warm")), DEFAULT_TEMPERATURE);
        assert_eq!(temperature(None), DEFAULT_TEMPERATURE);
    }

    #[test]
    fn times_are_hours_and_minutes() {
        assert_eq!(time(Some("22:30"), "21:00"), "22:30");
        assert_eq!(time(Some("7:05"), "21:00"), "7:05");
        assert_eq!(time(Some("24:00"), "21:00"), "21:00");
        assert_eq!(time(Some("12:60"), "21:00"), "21:00");
        assert_eq!(time(Some("noon"), "07:00"), "07:00");
        assert_eq!(time(None, "07:00"), "07:00");
    }

    #[test]
    fn the_profiles_go_warm_at_from_and_back_at_to() {
        let text = profiles("21:00", "07:00", 4000);
        assert!(text.contains("profile {\n    time = 07:00\n    identity = true\n}\n"));
        assert!(text.contains("profile {\n    time = 21:00\n    temperature = 4000\n}\n"));
    }

    #[test]
    fn the_on_message_says_the_schedule() {
        let light = Light {
            temperature: 3800,
            from: "21:00".into(),
            to: "07:00".into(),
            scheduled: true,
        };
        assert_eq!(light.on_message(), "On from 21:00 to 07:00 (3800K)");
        let light = Light {
            scheduled: false,
            ..light
        };
        assert_eq!(light.on_message(), "On (3800K)");
    }
}
