//! One setting as a row: its label and help text with the control that edits
//! it (toggle, slider, choice, text entry or a list of flags).

use std::collections::HashMap;

use iced::widget::{button, column, container, row, slider, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::Message;
use crate::reveal;
use crate::schema::{Control, Setting};
use crate::store::Value;
use crate::style;
use crate::ui;

/// Width of a control beside its label.
const CONTROL_WIDTH: f32 = 300.0;

/// `draft` is the text being typed into an entry, not yet applied.
/// `stacked` puts the control under its label (narrow panels).
/// The switch tree that is open, by setting file.
pub type OpenTree = Option<&'static str>;

/// A flag's default, from the setting's own defaults.
fn flag_default(s: &Setting, key: &str) -> bool {
    match s.default {
        crate::schema::Default::Flags(defaults) => defaults.iter().any(|(k, on)| *k == key && *on),
        _ => false,
    }
}

/// Whether a flag is on: what the file says, else its default, as the shell
/// reads `event-toasts.json`.
fn flag_on(s: &Setting, map: &serde_json::Value, key: &str) -> bool {
    map.get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| flag_default(s, key))
}

/// The options of a Flags or Toggles setting: (label, on, message that
/// flips it).
fn check_items(
    s: &'static Setting,
    values: &HashMap<&'static str, Value>,
) -> Option<Vec<(&'static str, bool, Option<Message>)>> {
    let file = s.file;
    match s.control {
        Control::Flags(flags) => {
            let map = match values.get(file) {
                Some(Value::Json(map)) => map.clone(),
                _ => serde_json::Value::Null,
            };
            Some(
                flags
                    .iter()
                    .map(|(key, label)| {
                        let on = flag_on(s, &map, key);
                        let mut next = map.as_object().cloned().unwrap_or_default();
                        next.insert(key.to_string(), serde_json::Value::Bool(!on));
                        (
                            *label,
                            on,
                            Some(Message::Set(file, Value::Json(serde_json::Value::Object(next)))),
                        )
                    })
                    .collect(),
            )
        }
        Control::Toggles(toggles) => Some(
            toggles
                .iter()
                .filter(|t| crate::hardware::has(t.file))
                .map(|t| {
                    let on = matches!(values.get(t.file), Some(Value::Bool(true)))
                        || (values.get(t.file).is_none() && t.default);
                    (t.label, on, Some(Message::Set(t.file, Value::Bool(!on))))
                })
                .collect(),
        ),
        _ => None,
    }
}

pub fn setting_row<'a>(
    s: &'static Setting,
    values: &HashMap<&'static str, Value>,
    draft: Option<&'a String>,
    fonts: &[&'static str],
    stacked: bool,
    highlighted: bool,
    open: OpenTree,
) -> Element<'a, Message> {
    // The symbol, the label and its help under it (UI.md).
    let mut name = row![text(s.label).size(14).color(style::FG)]
        .spacing(8)
        .align_y(Alignment::Center);
    if !is_default(s, values) {
        // Changed from the default: offer to put it back (UI.md).
        let reset = button(ui::icon(lucide_iced::bytes::ROTATE_CCW, 13.0))
            .on_press(Message::Reset(s.file))
            .padding([2, 6])
            .style(style::action(style::Action::Normal));
        name = name.push(ui::tip(reset, "Reset to default"));
    }
    let mut title = row![].spacing(12).align_y(Alignment::Center).width(Length::Fill);
    if let Some(glyph) = crate::icons::of(s.file) {
        title = title.push(container(ui::icon(glyph, 18.0)).width(26).center_x(26));
    }
    let label = title.push(ui::labelled(name, s.help));
    let control = control(s, values, draft, fonts, stacked, open);
    let line: Element<'a, Message> = match s.control {
        // A toggle is small enough to stay beside its label.
        Control::Toggle => row![label, control].spacing(16).align_y(Alignment::Center).into(),
        Control::Pills { .. } => column![label, control].spacing(8).into(),
        _ if stacked => column![label, control].spacing(10).into(),
        _ => row![label, control].spacing(16).align_y(Alignment::Center).into(),
    };
    // An open font picker lists its search and matches under the row.
    let line: Element<'a, Message> = match (open == Some(s.file), &s.control) {
        (true, Control::Font) => {
            let current = match values.get(s.file) {
                Some(Value::Text(t)) => t.clone(),
                _ => String::new(),
            };
            column![line, font_picker(s.file, &current, fonts, draft)]
                .spacing(10)
                .into()
        }
        _ => line,
    };
    // The id lets a search result scroll to this row (reveal.rs).
    container(line)
        .id(reveal::row_id(s.file))
        .padding([10, 14])
        .style(if highlighted {
            style::highlight
        } else {
            container::transparent
        })
        .into()
}

fn control<'a>(
    s: &'static Setting,
    values: &HashMap<&'static str, Value>,
    draft: Option<&'a String>,
    fonts: &[&'static str],
    stacked: bool,
    open: OpenTree,
) -> Element<'a, Message> {
    let file = s.file;
    // Under the label the control takes the full width; beside it, a fixed
    // one so the controls line up.
    let width = if stacked {
        Length::Fill
    } else {
        Length::Fixed(CONTROL_WIDTH)
    };
    // On/off options: a dropdown with a checkbox each (UI.md).
    let checks = |items: Vec<(&'static str, bool, Option<Message>)>| -> Element<'a, Message> {
        ui::check_select(items, open == Some(file), Message::ToggleList(file), width)
    };
    let value = values.get(s.file).cloned().unwrap_or_else(|| s.default_value());
    match (&s.control, value) {
        (Control::Toggle, Value::Bool(on)) => ui::switch(on, Some(move |b| Message::Set(file, Value::Bool(b)))),
        (Control::Number { min, max, step, unit }, Value::Int(n)) => {
            let shown = n.clamp(*min, *max) as i32;
            let bar = slider(*min as i32..=*max as i32, shown, move |v| {
                Message::Preview(file, Value::Int(v as i64))
            })
            .on_release(Message::Commit(file))
            .step(*step as i32);
            // Left and Right move it one step, written at once.
            let by = |d: i64| Message::Set(file, Value::Int((n + d).clamp(*min, *max)));
            let bar = crate::focus::focusable(bar, None).steps(Some((by(-step), by(*step))));
            slider_row(bar.into(), format!("{n} {unit}").trim().to_string(), width)
        }
        (
            Control::Scale {
                min,
                max,
                step,
                percent,
            },
            Value::Real(n),
        ) => {
            let label = if *percent {
                format!("{}%", (n * 100.0).round())
            } else {
                format!("{n:.2}×")
            };
            let bar = slider(*min..=*max, n.clamp(*min, *max), move |v| {
                Message::Preview(file, Value::Real(v))
            })
            .on_release(Message::Commit(file))
            .step(*step);
            let by = |d: f64| Message::Set(file, Value::Real((((n + d) / step).round() * step).clamp(*min, *max)));
            let bar = crate::focus::focusable(bar, None).steps(Some((by(-step), by(*step))));
            slider_row(bar.into(), label, width)
        }
        (Control::Choice(options), Value::Text(current)) => {
            let items = options
                .iter()
                .map(|(value, label)| {
                    let set = Message::Set(file, Value::Text(value.to_string()));
                    (*label, *value == current, Some(set))
                })
                .collect();
            ui::select(items, width)
        }
        (Control::Entry { placeholder }, Value::Text(current)) => {
            let input = text_input(placeholder, draft.map(String::as_str).unwrap_or(&current))
                .on_input(move |t| Message::Draft(file, t))
                .on_submit(Message::Submit(file))
                .padding([7, 10])
                .style(style::field)
                .width(width);
            match draft {
                Some(d) if *d != current => column![input, text("Press Enter to apply").size(11).color(style::YELLOW)]
                    .spacing(4)
                    .into(),
                _ => input.into(),
            }
        }
        (Control::Folder { placeholder, picture }, Value::Text(current)) => {
            let shown = draft.map(String::as_str).unwrap_or(&current);
            let field = text_input(placeholder, shown)
                .on_input(move |t| Message::Draft(file, t))
                .on_submit(Message::Submit(file));
            let chooser = if *picture {
                (lucide_iced::bytes::IMAGE, "Choose a picture")
            } else {
                (lucide_iced::bytes::FOLDER_OPEN, "Choose a folder")
            };
            let group = container(ui::input_icon_group(
                field,
                vec![(chooser.0, chooser.1, Some(Message::Browse(file)))],
            ))
            .width(width);
            match draft {
                Some(d) if *d != current => column![group, text("Press Enter to apply").size(11).color(style::YELLOW)]
                    .spacing(4)
                    .into(),
                _ => group.into(),
            }
        }
        (Control::Flags(_), Value::Json(_)) | (Control::Toggles(_), _) => {
            checks(check_items(s, values).unwrap_or_default())
        }
        (Control::Pills { placeholder }, Value::Json(list)) => {
            let items: Vec<String> = list
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            let pills = items.iter().enumerate().map(|(i, item)| {
                let remove = button(text("×").size(14))
                    .on_press(Message::RemovePill(file, i))
                    .padding([0, 4])
                    .style(style::pill_close);
                container(
                    row![text(item.clone()).size(13), remove]
                        .spacing(4)
                        .align_y(Alignment::Center),
                )
                .padding([3, 6])
                .style(style::pill)
                .into()
            });
            let mut list_view = column![].spacing(8);
            if items.is_empty() {
                list_view = list_view.push(text("No rules: nothing is dismissed").size(12).color(style::MUTED_DEEP));
            } else {
                list_view = list_view.push(iced::widget::Row::with_children(pills).spacing(6).wrap());
            }
            let typed = draft.map(String::as_str).unwrap_or("");
            let field = text_input(placeholder, typed)
                .on_input(move |t| Message::Draft(file, t))
                .on_submit(Message::AddPill(file));
            let add = (!typed.trim().is_empty()).then_some(Message::AddPill(file));
            list_view
                .push(ui::input_group(field, vec![("Add", add, style::Action::Primary)]))
                .into()
        }
        (Control::Font, Value::Text(current)) => {
            // The font in use, drawn in itself when installed, as a button
            // that opens the search under the row.
            let mut shown = text(current.clone())
                .size(14)
                .color(style::FG)
                .width(Length::Fill)
                .wrapping(text::Wrapping::None);
            if let Some(name) = fonts.iter().find(|f| **f == current) {
                shown = shown.font(iced::Font::with_name(name));
            }
            let chevron = if open == Some(file) {
                lucide_iced::bytes::CHEVRON_UP
            } else {
                lucide_iced::bytes::CHEVRON_DOWN
            };
            let head = button(
                row![shown, ui::icon(chevron, 14.0)]
                    .spacing(8)
                    .align_y(Alignment::Center),
            )
            .on_press(Message::ToggleList(file))
            .padding([6, 10])
            .width(width)
            .style(style::field_button);
            crate::focus::focusable(head, Some(Message::ToggleList(file))).into()
        }
        (Control::NumberChoice(options), Value::Int(current)) => {
            let items = options
                .iter()
                .map(|(n, label)| (*label, *n == current, Some(Message::Set(file, Value::Int(*n)))))
                .collect();
            ui::choice(items, width)
        }
        (Control::Pair { options, none, both }, Value::Text(current)) => {
            let on = pair_state(&current, options, both);
            let items = (0..2)
                .map(|i| {
                    let mut next = on;
                    next[i] = !next[i];
                    let stored = pair_value(next, options, none, both);
                    (
                        options[i].1,
                        on[i],
                        Some(Message::Set(file, Value::Text(stored.to_string()))),
                    )
                })
                .collect();
            checks(items)
        }
        // Values are read with the setting's own type and defaults are tested
        // to match, so a mismatch is a schema bug.
        (control, value) => text(format!("{file}: {value:?} does not fit {}", control.name()))
            .color(style::RED)
            .into(),
    }
}

/// Which of a pair's two options the stored value turns on.
fn pair_state(value: &str, options: &[(&str, &str); 2], both: &str) -> [bool; 2] {
    if value == both {
        [true, true]
    } else {
        [value == options[0].0, value == options[1].0]
    }
}

/// The stored value for a pair's on/off state.
fn pair_value<'s>(on: [bool; 2], options: &[(&'s str, &str); 2], none: &'s str, both: &'s str) -> &'s str {
    match on {
        [true, true] => both,
        [true, false] => options[0].0,
        [false, true] => options[1].0,
        [false, false] => none,
    }
}

/// Whether every file of the setting holds its default.
pub fn is_default(s: &Setting, values: &HashMap<&'static str, Value>) -> bool {
    // A flag the file lacks is at its default.
    if let (Control::Flags(flags), Some(Value::Json(map))) = (&s.control, values.get(s.file)) {
        return flags
            .iter()
            .all(|(key, _)| flag_on(s, map, key) == flag_default(s, key));
    }
    s.files()
        .into_iter()
        .all(|(file, _, default)| values.get(file).is_none_or(|v| *v == default))
}

/// A slider with its value written beside it.
fn slider_row<'a>(bar: Element<'a, Message>, value: String, width: Length) -> Element<'a, Message> {
    row![bar, text(value).size(13).color(style::FG_MUTED).width(72)]
        .spacing(12)
        .width(width)
        .align_y(Alignment::Center)
        .into()
}

/// The installed fonts matching the search, each drawn in itself.
fn font_picker<'a>(
    file: &'static str,
    current: &str,
    fonts: &[&'static str],
    draft: Option<&'a String>,
) -> Element<'a, Message> {
    let matches = crate::fonts::find(fonts, draft.map(String::as_str).unwrap_or(""))
        .into_iter()
        .map(|name| ui::PickerMatch {
            label: name.to_string(),
            font: Some(iced::Font::with_name(name)),
            detail: if name == current {
                "In use".into()
            } else {
                String::new()
            },
            on_pick: Message::Pick(file, Value::Text(name.to_string())),
        })
        .collect();
    ui::search_picker(
        "Search installed fonts",
        draft.map(String::as_str).unwrap_or(""),
        move |t| Message::Draft(file, t),
        matches,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_maps_both_ways() {
        let options = [("output", "System sound"), ("input", "Microphone")];
        for (value, on) in [
            ("none", [false, false]),
            ("output", [true, false]),
            ("input", [false, true]),
            ("both", [true, true]),
        ] {
            assert_eq!(pair_state(value, &options, "both"), on);
            assert_eq!(pair_value(on, &options, "none", "both"), value);
        }
        assert_eq!(pair_state("junk", &options, "both"), [false, false]);
    }

    #[test]
    fn knows_when_a_setting_is_at_its_default() {
        let s = crate::schema::all_settings().find(|s| s.file == "bar-height").unwrap();
        let mut values = HashMap::new();
        assert!(is_default(s, &values));
        values.insert("bar-height", Value::Int(36));
        assert!(is_default(s, &values));
        values.insert("bar-height", Value::Int(40));
        assert!(!is_default(s, &values));
        let group = crate::schema::all_settings()
            .find(|s| s.file == "sysmon-show-cpu")
            .unwrap();
        values.insert("sysmon-show-ram", Value::Bool(false));
        assert!(!is_default(group, &values));
    }

    fn event_toasts() -> &'static Setting {
        crate::schema::all_settings()
            .find(|s| s.file == "event-toasts.json")
            .unwrap()
    }

    fn toasts_shown(file: Option<serde_json::Value>) -> Vec<(&'static str, bool)> {
        let mut values = HashMap::new();
        if let Some(map) = file {
            values.insert("event-toasts.json", Value::Json(map));
        }
        check_items(event_toasts(), &values)
            .unwrap()
            .into_iter()
            .map(|(label, on, _)| (label, on))
            .collect()
    }

    #[test]
    fn a_flag_missing_from_the_file_shows_its_default() {
        let defaults = vec![
            ("Charger", true),
            ("VPN", true),
            ("Network", true),
            ("Audio output", false),
            ("Keyboard layout", false),
        ];
        // No file at all.
        assert_eq!(toasts_shown(None), defaults);
        // A file written before the Network switch existed.
        let old = serde_json::json!({"charger": true, "vpn": true, "audio": false, "layout": false});
        assert_eq!(toasts_shown(Some(old)), defaults);
        // What the file says wins over the default, in both directions.
        let set = serde_json::json!({"charger": false, "network": false, "layout": true});
        assert_eq!(
            toasts_shown(Some(set)),
            vec![
                ("Charger", false),
                ("VPN", true),
                ("Network", false),
                ("Audio output", false),
                ("Keyboard layout", true),
            ]
        );
    }

    #[test]
    fn flipping_a_missing_flag_writes_the_opposite_of_its_default() {
        let mut values = HashMap::new();
        values.insert("event-toasts.json", Value::Json(serde_json::json!({"audio": true})));
        let items = check_items(event_toasts(), &values).unwrap();
        let (_, _, press) = items.into_iter().find(|(label, _, _)| *label == "Network").unwrap();
        match press {
            Some(Message::Set("event-toasts.json", Value::Json(map))) => {
                assert_eq!(map.get("network"), Some(&serde_json::json!(false)));
                assert_eq!(map.get("audio"), Some(&serde_json::json!(true)));
            }
            _ => panic!("Network does not write the file"),
        }
    }

    #[test]
    fn a_file_without_the_new_flag_is_still_at_its_defaults() {
        let s = event_toasts();
        let mut values = HashMap::new();
        let old = serde_json::json!({"charger": true, "vpn": true, "audio": false, "layout": false});
        values.insert("event-toasts.json", Value::Json(old));
        assert!(is_default(s, &values));
        let turned_off = serde_json::json!({"charger": true, "vpn": true, "network": false, "audio": false});
        values.insert("event-toasts.json", Value::Json(turned_off));
        assert!(!is_default(s, &values));
    }
}
