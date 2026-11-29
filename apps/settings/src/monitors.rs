//! The monitors Hyprland knows, switched off ones too, from
//! `hyprctl monitors all -j`: each with its setup, its name for people, its
//! size and the resolutions it can be set to (resolutions.rs).

use crate::arrangement::{Placed, Tile};
use crate::hypr::MonitorSetup;
use crate::resolutions::{self, Resolution, split_mode};
use crate::system::{self, args};

/// Millimetres in an inch.
const MM_PER_INCH: f64 = 25.4;

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub name: String,
    /// "Built-in display", "DELL U2720Q".
    pub title: String,
    pub description: String,
    /// The diagonal, "16 inch"; "" when unknown.
    pub size: String,
    pub builtin: bool,
    pub setup: MonitorSetup,
    /// Largest first: the resolutions the monitor reports with its own aspect
    /// ratio, common lower ones with that aspect ratio, and the one in use.
    pub resolutions: Vec<Resolution>,
    /// The largest resolution the monitor reports, "1920 × 1200".
    pub native: String,
}

impl Monitor {
    pub fn on(&self) -> bool {
        !self.setup.disabled
    }

    /// Shows its own picture: on and mirroring none.
    pub fn in_layout(&self) -> bool {
        self.on() && self.setup.mirror.is_empty()
    }

    /// Its place in the layout, in logical pixels: the mode divided by the
    /// scale, turned with the rotation.
    pub fn tile(&self) -> Option<Tile> {
        let (width, height, _) = split_mode(&self.setup.mode)?;
        let (x, y) = self.setup.position.split_once('x')?;
        let scale = self.setup.scale.max(0.25);
        let (width, height) = if self.setup.transform % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        };
        Some(Tile {
            output: self.name.clone(),
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            width: width as f64 / scale,
            height: height as f64 / scale,
        })
    }
}

/// The monitors showing their own picture, as layout tiles.
pub fn placed(list: &[Monitor]) -> Vec<Placed> {
    list.iter()
        .filter(|m| m.in_layout())
        .filter_map(|m| {
            let (width, height, _) = split_mode(&m.setup.mode)?;
            Some(Placed {
                tile: m.tile()?,
                title: if m.builtin { "Built-in".into() } else { m.title.clone() },
                detail: format!("{width} × {height}"),
                builtin: m.builtin,
            })
        })
        .collect()
}

/// A laptop's own panel.
fn is_builtin(name: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|p| name.starts_with(p))
}

/// What people call the monitor: "Built-in display", its model, or its
/// output name. Panels often have only a code for a model ("0x1612").
fn title(name: &str, make: &str, model: &str) -> String {
    if is_builtin(name) {
        return "Built-in display".into();
    }
    let coded = model.is_empty() || model.starts_with("0x");
    match (coded, make.is_empty()) {
        (false, _) => model.to_string(),
        (true, false) => format!("{make} {name}"),
        (true, true) => name.to_string(),
    }
}

/// The diagonal from the physical size in millimetres: "14 inch",
/// "15.6 inch"; "" when unknown.
fn diagonal(width_mm: i64, height_mm: i64) -> String {
    if width_mm <= 0 || height_mm <= 0 {
        return String::new();
    }
    let inches = (width_mm as f64).hypot(height_mm as f64) / MM_PER_INCH;
    let tenths = (inches * 10.0).round() / 10.0;
    if tenths.fract() == 0.0 {
        format!("{tenths:.0} inch")
    } else {
        format!("{tenths:.1} inch")
    }
}

/// How a monitor's resolutions are found: (output, reported modes, mode in
/// use) to the list and the monitor's own resolution.
type Offer<'a> = &'a dyn Fn(&str, &[&str], &str) -> (Vec<Resolution>, String);

/// `hyprctl monitors all -j`.
pub fn parse(json: &str, offer: Offer) -> Result<Vec<Monitor>, String> {
    let list: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("unexpected hyprctl output: {e}"))?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let name = m["name"].as_str()?.to_string();
            let disabled = m["disabled"].as_bool().unwrap_or(false);
            let (width, height) = (m["width"].as_i64()?, m["height"].as_i64()?);
            // A switched off monitor has no mode of its own; it comes back
            // with its preferred one.
            let mode = if width > 0 && height > 0 {
                format!("{width}x{height}@{:.2}", m["refreshRate"].as_f64()?)
            } else {
                "preferred".to_string()
            };
            let available: Vec<&str> = m["availableModes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .collect();
            let (resolutions, native) = offer(&name, &available, &mode);
            let mirror = m["mirrorOf"].as_str().filter(|o| *o != "none").unwrap_or_default();
            let make = m["make"].as_str().unwrap_or_default();
            let model = m["model"].as_str().unwrap_or_default();
            Some(Monitor {
                title: title(&name, make, model),
                description: m["description"].as_str().unwrap_or_default().to_string(),
                size: diagonal(
                    m["physicalWidth"].as_i64().unwrap_or(0),
                    m["physicalHeight"].as_i64().unwrap_or(0),
                ),
                builtin: is_builtin(&name),
                setup: MonitorSetup {
                    output: name.clone(),
                    mode,
                    position: format!("{}x{}", m["x"].as_i64()?, m["y"].as_i64()?),
                    scale: m["scale"].as_f64()?,
                    transform: m["transform"].as_i64()?,
                    disabled,
                    mirror: mirror.to_string(),
                },
                resolutions,
                native,
                name,
            })
        })
        .collect())
}

pub fn read() -> Result<Vec<Monitor>, String> {
    let json = system::run_blocking("hyprctl", &args(&["monitors", "all", "-j"]), None)?;
    parse(&json, &resolutions::offered_cached)
}

/// Where a monitor switched on goes: right of the others in the layout.
pub fn free_place(list: &[Monitor], output: &str) -> String {
    let right = list
        .iter()
        .filter(|m| m.name != output && m.in_layout())
        .filter_map(|m| m.tile())
        .map(|t| t.x + t.width)
        .fold(0.0, f64::max);
    format!("{}x0", right.ceil() as i64)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// A test monitor as `hyprctl monitors all -j` lists it: `size` is its
    /// mode (0 × 0 while off), `mm` its physical size.
    pub fn monitor(name: &str, model: &str, size: (i64, i64), mm: (i64, i64), disabled: bool) -> serde_json::Value {
        json!({
            "name": name, "make": "Maker", "model": model, "description": format!("Maker {model}"),
            "width": size.0, "height": size.1, "refreshRate": 60.0, "x": 0, "y": 0, "scale": 1.0,
            "transform": 0, "disabled": disabled, "mirrorOf": "none",
            "physicalWidth": mm.0, "physicalHeight": mm.1, "availableModes": ["2560x1440@60.00Hz"],
        })
    }

    pub fn parse_test(list: &[serde_json::Value]) -> Vec<Monitor> {
        let offer = |_: &str, available: &[&str], current: &str| resolutions::offered(available, current);
        parse(&serde_json::Value::from(list.to_vec()).to_string(), &offer).unwrap()
    }

    #[test]
    fn reads_monitors() {
        // 508 × 381 mm is a 3:4:5 triangle with a 635 mm diagonal: 25 inch.
        let list = parse_test(&[
            monitor("eDP-1", "0x1612", (2560, 1440), (0, 0), false),
            monitor("DP-1", "Model 25", (0, 0), (508, 381), true),
        ]);
        let laptop = &list[0];
        assert_eq!(laptop.title, "Built-in display");
        assert_eq!(laptop.size, "");
        assert!(laptop.builtin && laptop.on() && laptop.in_layout());
        assert_eq!(laptop.setup.mode, "2560x1440@60.00");
        let external = &list[1];
        assert_eq!(external.title, "Model 25");
        assert_eq!(external.size, "25 inch");
        assert!(!external.on());
        assert_eq!(external.setup.mode, "preferred");
        let offer = |_: &str, available: &[&str], current: &str| resolutions::offered(available, current);
        assert!(parse("nope", &offer).is_err());
    }

    #[test]
    fn places_monitors_in_logical_pixels() {
        let mut laptop = monitor("eDP-1", "0x1612", (2560, 1440), (0, 0), false);
        laptop["scale"] = json!(1.25);
        let list = parse_test(&[laptop, monitor("DP-1", "Model 25", (0, 0), (0, 0), true)]);
        // Only the laptop is on: 2560 × 1440 at 125% takes 2048 × 1152.
        let tiles = placed(&list);
        assert_eq!(tiles.len(), 1);
        assert_eq!(
            (tiles[0].tile.width, tiles[0].tile.height),
            (2560.0 / 1.25, 1440.0 / 1.25)
        );
        // Switched on, the other one goes right of it.
        assert_eq!(free_place(&list, "DP-1"), format!("{}x0", (2560.0 / 1.25) as i64));
    }

    #[test]
    fn names_monitors() {
        assert_eq!(title("HDMI-A-1", "", ""), "HDMI-A-1");
        assert_eq!(title("DP-2", "Maker", "0x0BCA"), "Maker DP-2");
        assert_eq!(diagonal(0, 0), "");
        // Twice the 3:4:5 triangle above: 50 inch. No height, no size.
        assert_eq!(diagonal(1016, 762), "50 inch");
        assert_eq!(diagonal(28, 0), "");
    }
}
