//! Text and pictures around the lock screen: clock, date, weather, battery,
//! now playing. The hyprlock-*.sh scripts stay the source; they honour the
//! settings app's lock-show-* switches and always exit 0.

use std::path::PathBuf;
use std::process::Stdio;

use iced::Color;

use crate::look::MUTED;

/// Album art, written by `hyprlock-art.sh`; absent when nothing plays.
pub const ART_PATH: &str = "/tmp/hyprlock-art.jpg";

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// The blurred lock background `hyprlock-art.sh` makes before each lock.
pub fn background() -> PathBuf {
    home().join(".cache/dots-lock/background.jpg")
}

pub fn avatar() -> PathBuf {
    home().join(".config/hypr/avatar.png")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Weather {
    pub glyph: String,
    pub glyph_color: Color,
    pub text: String,
}

/// Reads `hyprlock-weather.sh`'s line: an optional
/// `<span foreground='#rrggbb'>GLYPH</span>` (either quote) and plain text.
pub fn parse_weather(line: &str) -> Option<Weather> {
    let line = line.trim_end();
    if line.trim().is_empty() {
        return None;
    }
    let plain = || Weather {
        glyph: String::new(),
        glyph_color: MUTED,
        text: line.to_string(),
    };
    let Some(rest) = line.strip_prefix("<span foreground=") else {
        return Some(plain());
    };
    let quote = rest.chars().next()?;
    let rest = &rest[quote.len_utf8()..];
    let Some((color, rest)) = rest.split_once(quote) else {
        return Some(plain());
    };
    let Some((glyph, text)) = rest.strip_prefix('>').and_then(|rest| rest.split_once("</span>")) else {
        return Some(plain());
    };
    Some(Weather {
        glyph: glyph.to_string(),
        glyph_color: parse_hex(color).unwrap_or(MUTED),
        text: text.to_string(),
    })
}

fn parse_hex(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

/// Output of `bash ~/.config/scripts/<script> [arg]` without the trailing
/// newline; "" when it fails.
pub async fn run(script: &'static str, arg: Option<&'static str>) -> String {
    let path = home().join(".config/scripts").join(script);
    let mut command = tokio::process::Command::new("bash");
    command.arg(path).args(arg).stdin(Stdio::null()).stderr(Stdio::null());
    output(command).await
}

async fn output(mut command: tokio::process::Command) -> String {
    match command.output().await {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string(),
        _ => String::new(),
    }
}

async fn date(format: &str) -> String {
    let mut command = tokio::process::Command::new("date");
    command.arg(format).stdin(Stdio::null()).stderr(Stdio::null());
    output(command).await
}

/// `date` format of the clock: 24-hour like hyprlock's `$TIME`, or 12-hour
/// without a leading zero (lock-clock "12").
pub fn clock_format(twelve_hour: bool) -> &'static str {
    if twelve_hour { "+%-I:%M" } else { "+%H:%M" }
}

pub async fn clock(twelve_hour: bool) -> String {
    date(clock_format(twelve_hour)).await
}

pub async fn day() -> String {
    date("+%A  ·  %d %B").await
}

/// The album art's bytes, or `None` when nothing plays. Runs the script
/// first so the file is current.
pub async fn art() -> Option<Vec<u8>> {
    run("hyprlock-art.sh", Some("--print")).await;
    tokio::fs::read(ART_PATH).await.ok().filter(|bytes| !bytes.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_weather_span() {
        let weather = parse_weather("<span foreground='#ffc531'>󰖙</span>  3°  clear").unwrap();
        assert_eq!(weather.glyph, "󰖙");
        assert_eq!(weather.glyph_color, Color::from_rgb8(0xff, 0xc5, 0x31));
        assert_eq!(weather.text, "  3°  clear");
    }

    #[test]
    fn parses_double_quoted_span() {
        let weather = parse_weather("<span foreground=\"#6fb0ff\">󰖕</span>  -2°  cloudy").unwrap();
        assert_eq!(weather.glyph, "󰖕");
        assert_eq!(weather.glyph_color, Color::from_rgb8(0x6f, 0xb0, 0xff));
        assert_eq!(weather.text, "  -2°  cloudy");
    }

    #[test]
    fn plain_weather_line() {
        let weather = parse_weather("3°").unwrap();
        assert_eq!(weather.glyph, "");
        assert_eq!(weather.glyph_color, MUTED);
        assert_eq!(weather.text, "3°");
    }

    #[test]
    fn clock_formats() {
        assert_eq!(clock_format(false), "+%H:%M");
        assert_eq!(clock_format(true), "+%-I:%M");
    }

    #[test]
    fn empty_weather_is_none() {
        assert!(parse_weather("").is_none());
        assert!(parse_weather("  \n").is_none());
    }

    #[test]
    fn bad_colour_falls_back_to_muted() {
        let weather = parse_weather("<span foreground='#zzz'>󰖙</span>  3°").unwrap();
        assert_eq!(weather.glyph_color, MUTED);
        assert_eq!(weather.glyph, "󰖙");
    }
}
