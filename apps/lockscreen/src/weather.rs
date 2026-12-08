//! The weather corner, fetched by the lock screen itself (what
//! hyprlock-weather.sh did): open-meteo, the shell's weather settings, the
//! same glyphs, labels and colours, a geocode cache and a reading cache.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::options;

const GEOCODE_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
const CURL_LIMIT: &str = "8";
/// Readings older than this are not shown as current (3 hours).
const STALE_SECONDS: u64 = 10_800;

/// Glyph, label and colour for a WMO weather code, as WeatherService.qml.
pub fn describe(code: u32, day: bool) -> (&'static str, &'static str, &'static str) {
    match code {
        0 if day => ("󰖙", "clear", "#ffc531"),
        0 => ("󰖔", "clear", "#b57bff"),
        1..=2 if day => ("󰖕", "partly cloudy", "#6fb0ff"),
        1..=2 => ("󰼱", "partly cloudy", "#b57bff"),
        3 => ("󰖐", "overcast", "#94a3b8"),
        4..=48 => ("󰖑", "fog", "#94a3b8"),
        49..=57 => ("󰖗", "drizzle", "#2ee6d6"),
        58..=67 | 80..=82 => ("󰖖", "rain", "#4c9aff"),
        68..=77 | 85 | 86 => ("󰖘", "snow", "#6fb0ff"),
        _ => ("󰖓", "thunderstorm", "#b57bff"),
    }
}

/// printf's `%.0f`: halves go to the even neighbour.
pub fn rounded(temperature: f64) -> i64 {
    temperature.round_ties_even() as i64
}

/// The corner line in the format status.rs parses (and the cache holds).
pub fn line(code: u32, temperature: f64, day: bool) -> String {
    let (glyph, label, color) = describe(code, day);
    format!(
        "<span foreground='{color}'>{glyph}</span>  {}°  {label}",
        rounded(temperature)
    )
}

pub fn parse_forecast(json: &str) -> Option<(u32, f64, bool)> {
    let value: Value = serde_json::from_str(json).ok()?;
    let current = value.get("current")?;
    let code = u32::try_from(current.get("weather_code")?.as_u64()?).ok()?;
    let temperature = current.get("temperature_2m")?.as_f64()?;
    let day = current.get("is_day")?.as_u64()? == 1;
    Some((code, temperature, day))
}

/// "lat,lon" of the first geocoding result.
pub fn parse_coordinates(json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(json).ok()?;
    let first = value.get("results")?.get(0)?;
    let latitude = first.get("latitude")?.as_f64()?;
    let longitude = first.get("longitude")?.as_f64()?;
    Some(format!("{latitude},{longitude}"))
}

pub fn unit(fahrenheit: Option<&str>) -> &'static str {
    match fahrenheit {
        Some("1" | "true") => "fahrenheit",
        _ => "celsius",
    }
}

/// The weather-location setting with runs of spaces collapsed (`xargs`).
pub fn location(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn stale(age_seconds: u64) -> bool {
    age_seconds > STALE_SECONDS
}

/// The geocode cache holds "location<TAB>lat,lon" for one location.
pub fn cached_coordinates(cache: &str, location: &str) -> Option<String> {
    let (name, coordinates) = cache.lines().next()?.split_once('\t')?;
    (name == location).then(|| coordinates.to_string())
}

fn cache_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
}

async fn curl(args: &[&str]) -> Option<String> {
    let out = tokio::process::Command::new("curl")
        .args(["-fsSL", "--max-time", CURL_LIMIT])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The last reading, unless it is stale.
fn from_cache(path: &PathBuf) -> String {
    let fresh = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| !stale(age.as_secs()));
    if !fresh {
        return String::new();
    }
    std::fs::read_to_string(path).unwrap_or_default().trim_end().to_string()
}

/// The corner line, or "" when weather is off, unset or unknown.
pub async fn fetch(show: bool) -> String {
    if !show {
        return String::new();
    }
    let settings = options::store_dir();
    let place = location(&options::read(&settings, "weather-location").unwrap_or_default());
    if place.is_empty() {
        return String::new();
    }
    let unit = unit(options::read(&settings, "weather-fahrenheit").as_deref());
    let cache = cache_dir().join("hyprlock-weather");
    let geo_cache = cache_dir().join("hyprlock-weather-geo");

    let mut coordinates = std::fs::read_to_string(&geo_cache)
        .ok()
        .and_then(|text| cached_coordinates(&text, &place));
    if coordinates.is_none() {
        let name = format!("name={place}");
        let found = curl(&["-G", "--data-urlencode", &name, "--data", "count=1", GEOCODE_URL])
            .await
            .and_then(|json| parse_coordinates(&json));
        let Some(found) = found else { return from_cache(&cache) };
        let _ = std::fs::write(&geo_cache, format!("{place}\t{found}\n"));
        coordinates = Some(found);
    }
    let coordinates = coordinates.unwrap_or_default();
    let Some((latitude, longitude)) = coordinates.split_once(',') else {
        return from_cache(&cache);
    };
    let url = format!(
        "{FORECAST_URL}?latitude={latitude}&longitude={longitude}&current=temperature_2m,weather_code,is_day&temperature_unit={unit}"
    );
    let Some((code, temperature, day)) = curl(&[&url]).await.and_then(|json| parse_forecast(&json)) else {
        return from_cache(&cache);
    };
    let text = line(code, temperature, day);
    let temporary = cache.with_extension("tmp");
    if std::fs::write(&temporary, format!("{text}\n")).is_ok() {
        let _ = std::fs::rename(&temporary, &cache);
    }
    text
}

/// How often the weather is fetched while locked (hyprlock's interval).
pub const EVERY: Duration = Duration::from_secs(600);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmo_codes_map_like_the_shell() {
        assert_eq!(describe(0, true), ("󰖙", "clear", "#ffc531"));
        assert_eq!(describe(0, false), ("󰖔", "clear", "#b57bff"));
        assert_eq!(describe(2, true), ("󰖕", "partly cloudy", "#6fb0ff"));
        assert_eq!(describe(1, false), ("󰼱", "partly cloudy", "#b57bff"));
        assert_eq!(describe(3, true), ("󰖐", "overcast", "#94a3b8"));
        assert_eq!(describe(45, true), ("󰖑", "fog", "#94a3b8"));
        assert_eq!(describe(53, true), ("󰖗", "drizzle", "#2ee6d6"));
        assert_eq!(describe(63, true), ("󰖖", "rain", "#4c9aff"));
        assert_eq!(describe(81, true), ("󰖖", "rain", "#4c9aff"));
        assert_eq!(describe(73, true), ("󰖘", "snow", "#6fb0ff"));
        assert_eq!(describe(86, true), ("󰖘", "snow", "#6fb0ff"));
        assert_eq!(describe(95, true), ("󰖓", "thunderstorm", "#b57bff"));
    }

    #[test]
    fn temperatures_round_like_printf() {
        assert_eq!(rounded(3.9), 4);
        assert_eq!(rounded(-0.4), 0);
        assert_eq!(rounded(2.5), 2);
        assert_eq!(rounded(3.5), 4);
        assert_eq!(rounded(-2.6), -3);
    }

    #[test]
    fn the_line_has_the_cached_format() {
        assert_eq!(line(3, 3.9, true), "<span foreground='#94a3b8'>󰖐</span>  4°  overcast");
    }

    #[test]
    fn reads_a_forecast() {
        let json = r#"{"current":{"time":"x","temperature_2m":-1.4,"weather_code":71,"is_day":0}}"#;
        assert_eq!(parse_forecast(json), Some((71, -1.4, false)));
        assert_eq!(parse_forecast(r#"{"current":{}}"#), None);
        assert_eq!(parse_forecast("not json"), None);
    }

    #[test]
    fn reads_coordinates() {
        let json = r#"{"results":[{"name":"Tallinn","latitude":59.437,"longitude":24.7535}]}"#;
        assert_eq!(parse_coordinates(json).as_deref(), Some("59.437,24.7535"));
        assert_eq!(parse_coordinates(r#"{"generationtime_ms":0.1}"#), None);
    }

    #[test]
    fn fahrenheit_from_the_setting() {
        assert_eq!(unit(Some("1")), "fahrenheit");
        assert_eq!(unit(Some("true")), "fahrenheit");
        assert_eq!(unit(Some("0")), "celsius");
        assert_eq!(unit(None), "celsius");
    }

    #[test]
    fn location_spaces_collapse() {
        assert_eq!(location("  New   York \n"), "New York");
        assert_eq!(location("   "), "");
    }

    #[test]
    fn old_readings_are_stale() {
        assert!(!stale(10_800));
        assert!(stale(10_801));
    }

    #[test]
    fn the_geocode_cache_is_per_location() {
        assert_eq!(
            cached_coordinates("Tallinn\t59.4,24.7\n", "Tallinn").as_deref(),
            Some("59.4,24.7")
        );
        assert_eq!(cached_coordinates("Tallinn\t59.4,24.7\n", "Tartu"), None);
        assert_eq!(cached_coordinates("", "Tartu"), None);
    }
}
