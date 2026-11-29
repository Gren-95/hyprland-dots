//! `settings schema`: every panel, section and setting as JSON, with the
//! icons as SVG text, for the web demo (hyprland-dots-demo renders its
//! settings page from this, so it matches the app).

use serde_json::{Value as Json, json};

use crate::hyprpage::{self, Format, Row};
use crate::schema::{Control, Default, PANELS, PARTS, Setting};

fn svg(icon: &[u8]) -> Json {
    Json::String(String::from_utf8_lossy(icon).into_owned())
}

fn control(c: &Control) -> Json {
    let pairs = |list: &[(&str, &str)]| -> Json {
        list.iter()
            .map(|(value, label)| json!({"value": value, "label": label}))
            .collect()
    };
    match c {
        Control::Toggle => json!({"kind": "toggle"}),
        Control::Number { min, max, step, unit } => {
            json!({"kind": "number", "min": min, "max": max, "step": step, "unit": unit})
        }
        Control::Scale {
            min,
            max,
            step,
            percent,
        } => json!({"kind": "scale", "min": min, "max": max, "step": step, "percent": percent}),
        Control::Choice(list) => json!({"kind": "choice", "choices": pairs(list)}),
        Control::Entry { placeholder } => json!({"kind": "entry", "placeholder": placeholder}),
        Control::Flags(list) => json!({"kind": "flags", "choices": pairs(list)}),
        Control::Toggles(list) => json!({
            "kind": "toggles",
            "toggles": list
                .iter()
                .map(|t| json!({"file": t.file, "label": t.label, "default": t.default}))
                .collect::<Vec<_>>(),
        }),
        Control::Font => json!({"kind": "font"}),
        Control::Folder { placeholder, picture } => {
            json!({"kind": "folder", "placeholder": placeholder, "picture": picture})
        }
        Control::Pills { placeholder } => json!({"kind": "pills", "placeholder": placeholder}),
        Control::NumberChoice(list) => json!({
            "kind": "numberChoice",
            "choices": list.iter().map(|(v, l)| json!({"value": v, "label": l})).collect::<Vec<_>>(),
        }),
        Control::Pair { options, none, both } => json!({
            "kind": "pair",
            "choices": pairs(options),
            "none": none,
            "both": both,
        }),
    }
}

fn default(d: &Default) -> Json {
    match d {
        Default::Bool(b) => json!(b),
        Default::Int(n) => json!(n),
        Default::Real(r) => json!(r),
        Default::Text(t) => json!(t),
        Default::HomePath(p) => json!(format!("~/{p}")),
        Default::Flags(list) => list.iter().map(|(k, on)| ((*k).to_string(), json!(on))).collect(),
        Default::List(list) => json!(list),
    }
}

fn setting(s: &Setting) -> Json {
    json!({
        "file": s.file,
        "label": s.label,
        "help": s.help,
        "icon": crate::icons::of(s.file).map_or(Json::Null, svg),
        "control": control(&s.control),
        "default": default(&s.default),
    })
}

/// A Hyprland option row (Windows, Mouse, Gaming) as a setting; its default
/// is Hyprland's own, so none is given.
fn hypr_row(r: &Row) -> Json {
    let choices = |list: Vec<(String, &str)>| -> Json {
        list.into_iter()
            .map(|(value, label)| json!({"value": value, "label": label}))
            .collect()
    };
    let (label, help, control) = match r {
        Row::Toggle { label, help, .. } => (label, help, json!({"kind": "toggle"})),
        Row::Binary {
            label, help, off, on, ..
        } => (
            label,
            help,
            json!({"kind": "choice", "choices": choices(vec![("false".into(), off), ("true".into(), on)])}),
        ),
        Row::Choice {
            label, help, options, ..
        } => (
            label,
            help,
            json!({"kind": "choice", "choices": choices(options.iter().map(|(v, l)| ((*v).to_string(), *l)).collect())}),
        ),
        Row::IntChoice {
            label, help, options, ..
        } => (
            label,
            help,
            json!({"kind": "choice", "choices": choices(options.iter().map(|(v, l)| (v.to_string(), *l)).collect())}),
        ),
        Row::Slider {
            label,
            help,
            min,
            max,
            step,
            format,
            ..
        } => {
            let control = match format {
                Format::Unit(unit) => json!({"kind": "number", "min": min, "max": max, "step": step, "unit": unit}),
                Format::Times => json!({"kind": "scale", "min": min, "max": max, "step": step, "percent": false}),
                Format::Percent => json!({"kind": "scale", "min": min, "max": max, "step": step, "percent": true}),
                Format::Signed => {
                    json!({"kind": "scale", "min": min, "max": max, "step": step, "percent": true, "signed": true})
                }
            };
            (label, help, control)
        }
    };
    json!({
        "file": format!("hypr:{}", r.option()),
        "label": label,
        "help": help,
        "icon": crate::icons::of_option(r.option()).map_or(Json::Null, svg),
        "control": control,
        "default": Json::Null,
    })
}

/// The Hyprland option sections a panel shows, by its id.
fn hypr_sections(panel: &str) -> &'static [hyprpage::Section] {
    match panel {
        "windows" => crate::windows::SECTIONS,
        "mouse" => crate::mouse::SECTIONS,
        "gaming" => crate::gaming::DISPLAY,
        _ => &[],
    }
}

/// The whole schema as JSON.
pub fn schema() -> Json {
    let panels: Vec<Json> = PANELS
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "title": p.title,
                "group": p.group.title(),
                "page": format!("{:?}", p.page),
                "icon": svg(p.glyph),
                "keywords": p.keywords,
                "sections": hypr_sections(p.id).iter().map(|s| json!({
                    "title": s.title,
                    "hyprland": true,
                    "settings": s.rows.iter().map(hypr_row).collect::<Vec<_>>(),
                })).chain(p.sections.iter().map(|s| json!({
                    "title": s.title,
                    "settings": s.settings.iter().map(setting).collect::<Vec<_>>(),
                }))).collect::<Vec<_>>(),
                "parts": PARTS.iter().filter(|part| part.panel == p.id)
                    .map(|part| json!({"title": part.title, "words": part.words}))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "panels": panels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_panel_with_its_settings_and_icons() {
        let s = schema();
        let panels = s["panels"].as_array().unwrap();
        assert_eq!(panels.len(), PANELS.len());
        let sound = panels.iter().find(|p| p["id"] == "sound").unwrap();
        assert!(sound["icon"].as_str().unwrap().starts_with("<svg"));
        let step = sound["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|sec| sec["settings"].as_array().unwrap().iter())
            .find(|st| st["file"] == "volume-step")
            .unwrap();
        assert_eq!(step["control"]["kind"], "number");
        assert_eq!(step["default"], 5);
        // Hyprland's own options come along for the pages that show them.
        let windows = panels.iter().find(|p| p["id"] == "windows").unwrap();
        assert!(windows["sections"][0]["hyprland"] == true);
        assert!(
            windows["sections"][0]["settings"][0]["file"]
                .as_str()
                .unwrap()
                .starts_with("hypr:")
        );
        let services = panels.iter().find(|p| p["id"] == "services").unwrap();
        assert!(
            services["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|part| part["title"] == "Syncs")
        );
    }
}
