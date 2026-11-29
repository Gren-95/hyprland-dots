//! Firmware (BIOS) settings on the Power & lock panel, through the kernel's
//! firmware-attributes class (dell-wmi-sysman on Dell laptops). What shows
//! comes from the machine: a setting from KNOWN appears when the firmware
//! has it, with the choices the firmware lists (possible_values); without
//! any of them the section is missing. Their values are readable by root
//! only, so Show reads them all with one administrator password (`pkexec
//! cat`) and a change writes one (`pkexec tee`), asking again. Some changes
//! apply at the next start; the kernel's pending_reboot says so.

use iced::widget::{container, row, text};
use iced::{Alignment, Element, Length, Task};
use lucide_iced::bytes as ico;

use crate::style::{self, Action};
use crate::system::{self, args};
use crate::ui::{self, Icon};

const CLASS: &str = "/sys/class/firmware-attributes";

/// A firmware setting the app knows how to describe.
struct Known {
    name: &'static str,
    label: &'static str,
    help: &'static str,
    glyph: Icon,
}

const KNOWN: &[Known] = &[
    Known {
        name: "PrimaryBattChargeCfg",
        label: "Battery charging",
        help: "How the firmware charges the battery; Custom keeps it between the Limit charging levels",
        glyph: ico::BATTERY_CHARGING,
    },
    Known {
        name: "KbdBacklightTimeoutAc",
        label: "Keyboard light on the charger",
        help: "How long the keyboard light stays on after the last key press",
        glyph: ico::KEYBOARD,
    },
    Known {
        name: "KbdBacklightTimeoutBatt",
        label: "Keyboard light on battery",
        help: "How long the keyboard light stays on after the last key press",
        glyph: ico::KEYBOARD,
    },
    Known {
        name: "FnLock",
        label: "Fn lock",
        help: "Fn+Esc locks the top row keys to their other function",
        glyph: ico::LOCK_KEYHOLE,
    },
    Known {
        name: "FnLockMode",
        label: "Top row keys",
        help: "Which function the top row keys give without Fn, named as in the BIOS setup",
        glyph: ico::KEYBOARD_MUSIC,
    },
    Known {
        name: "UsbPowerShare",
        label: "USB charging when off",
        help: "The USB port with the battery mark charges a phone while the laptop is off or asleep",
        glyph: ico::USB,
    },
    Known {
        name: "PowerOnLidOpen",
        label: "Start when the lid opens",
        help: "Opening the lid turns the laptop on",
        glyph: ico::LAPTOP,
    },
    Known {
        name: "WakeOnAc",
        label: "Start when plugged in",
        help: "Plugging in the charger turns the laptop on",
        glyph: ico::PLUG_ZAP,
    },
    Known {
        name: "WakeOnDock",
        label: "Start from a dock",
        help: "A Dell USB-C dock turns the laptop on",
        glyph: ico::CABLE,
    },
];

/// Words for the firmware's own value names.
pub fn value_label(value: &str) -> String {
    match value {
        "Disabled" => "Off".into(),
        "Enabled" => "On".into(),
        "Express" => "Express (fast)".into(),
        "PrimAcUse" => "Mostly on the charger".into(),
        "Never" => "Always on".into(),
        "DisableStandard" => "Standard".into(),
        "EnableSecondary" => "Secondary".into(),
        _ => {
            // Timeouts: "5s", "1m".
            let (number, unit) = value.split_at(value.len().saturating_sub(1));
            match (number.parse::<u32>(), unit) {
                (Ok(n), "s") => format!("{n} s"),
                (Ok(n), "m") => format!("{n} min"),
                (Ok(n), "h") => format!("{n} h"),
                _ => value.to_string(),
            }
        }
    }
}

/// A firmware setting this machine has.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    /// Its folder under the firmware-attributes class.
    pub dir: String,
    pub name: &'static str,
    pub choices: Vec<String>,
    /// The words shown for each choice (value_label).
    pub labels: Vec<String>,
    /// None until Show read it.
    pub current: Option<String>,
}

impl Attr {
    /// Two choices, Disabled and Enabled: a switch.
    fn is_switch(&self) -> bool {
        self.choices.len() == 2 && self.choices.iter().all(|c| c == "Disabled" || c == "Enabled")
    }
}

/// `possible_values`: "Disabled;Enabled;".
pub fn parse_choices(text: &str) -> Vec<String> {
    text.trim()
        .split(';')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(String::from)
        .collect()
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// The firmware-attributes devices (dell-wmi-sysman).
fn devices() -> Vec<String> {
    std::fs::read_dir(CLASS)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| format!("{CLASS}/{}", e.file_name().to_string_lossy()))
        .collect()
}

/// The KNOWN settings this machine's firmware has, in KNOWN order. Only
/// enumerations are shown.
pub fn find() -> Vec<Attr> {
    let devices = devices();
    KNOWN
        .iter()
        .filter_map(|k| {
            devices.iter().find_map(|dev| {
                let dir = format!("{dev}/attributes/{}", k.name);
                (read(&format!("{dir}/type"))? == "enumeration").then_some(())?;
                let choices = parse_choices(&read(&format!("{dir}/possible_values"))?);
                (!choices.is_empty()).then(|| Attr {
                    dir,
                    name: k.name,
                    labels: choices.iter().map(|c| value_label(c)).collect(),
                    choices,
                    current: None,
                })
            })
        })
        .collect()
}

/// Whether a change waits for a restart (any device's pending_reboot).
fn pending_reboot() -> bool {
    devices()
        .iter()
        .any(|dev| read(&format!("{dev}/attributes/pending_reboot")).as_deref() == Some("1"))
}

fn known(name: &str) -> &'static Known {
    KNOWN.iter().find(|k| k.name == name).unwrap_or(&KNOWN[0])
}

#[derive(Default)]
pub struct State {
    attrs: Vec<Attr>,
    /// Show read the values.
    shown: bool,
    /// Reading or writing; the name of the setting being written.
    busy: Option<&'static str>,
    reboot: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Vec<Attr>, bool),
    Show,
    Read(Result<String, String>),
    Set(&'static str, String),
    Written(&'static str, String, Result<(), String>),
}

impl State {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                return Task::perform(system::spawn(|| (find(), pending_reboot())), |r| {
                    let (attrs, reboot) = r.unwrap_or_default();
                    Msg::Loaded(attrs, reboot)
                });
            }
            Msg::Loaded(mut attrs, reboot) => {
                // Values read earlier stay while the setting is still there.
                for a in &mut attrs {
                    a.current = self
                        .attrs
                        .iter()
                        .find(|o| o.dir == a.dir)
                        .and_then(|o| o.current.clone());
                }
                self.attrs = attrs;
                self.reboot = reboot;
            }
            Msg::Show => {
                self.busy = Some("");
                self.error = None;
                let mut list = vec!["cat".to_string()];
                list.extend(self.attrs.iter().map(|a| format!("{}/current_value", a.dir)));
                return Task::perform(system::run("pkexec", list, None), Msg::Read);
            }
            Msg::Read(Ok(out)) => {
                self.busy = None;
                let values: Vec<&str> = out.lines().map(str::trim).collect();
                if values.len() == self.attrs.len() {
                    for (a, v) in self.attrs.iter_mut().zip(values) {
                        a.current = Some(v.to_string());
                    }
                    self.shown = true;
                } else {
                    self.error = Some("Could not read the firmware settings".into());
                }
            }
            Msg::Read(Err(e)) => {
                self.busy = None;
                self.error = Some(system::polkit_error(&e).replacen("Not changed", "Not shown", 1));
            }
            Msg::Set(name, value) => {
                let Some(a) = self.attrs.iter().find(|a| a.name == name) else {
                    return Task::none();
                };
                // Only a value the firmware lists is written.
                if !a.choices.contains(&value) {
                    return Task::none();
                }
                self.busy = Some(name);
                self.error = None;
                let path = format!("{}/current_value", a.dir);
                return Task::perform(
                    system::run("pkexec", args(&["tee", &path]), Some(value.clone())),
                    move |r| Msg::Written(name, value.clone(), r.map(|_| ())),
                );
            }
            Msg::Written(name, value, r) => {
                self.busy = None;
                match r {
                    Ok(()) => {
                        if let Some(a) = self.attrs.iter_mut().find(|a| a.name == name) {
                            a.current = Some(value);
                        }
                        self.reboot = pending_reboot();
                    }
                    Err(e) => self.error = Some(system::polkit_error(&e)),
                }
            }
        }
        Task::none()
    }

    /// The rows of the Firmware section, or None when the firmware has none
    /// of the KNOWN settings.
    pub fn rows(&self) -> Option<Vec<Element<'_, Msg>>> {
        if self.attrs.is_empty() {
            return None;
        }
        if !self.shown {
            let control = if self.busy.is_some() {
                ui::note("Working…")
            } else {
                ui::action("Show", Some(Msg::Show), Action::Normal)
            };
            return Some(vec![ui::item(
                ico::CPU,
                "Firmware settings".into(),
                format!("{} settings · shown with the administrator password", self.attrs.len()),
                vec![control],
            )]);
        }
        let idle = self.busy.is_none();
        let mut rows: Vec<Element<'_, Msg>> = self.attrs.iter().map(|a| self.row(a, idle)).collect();
        if self.reboot {
            rows.push(ui::note("Some changes apply after a restart"));
        }
        Some(rows)
    }

    fn row<'a>(&'a self, a: &'a Attr, idle: bool) -> Element<'a, Msg> {
        let k = known(a.name);
        let current = a.current.as_deref().unwrap_or("");
        let control = if self.busy == Some(a.name) {
            ui::note("Working…")
        } else if a.is_switch() {
            let name = a.name;
            ui::switch(
                current == "Enabled",
                idle.then_some(move |on: bool| Msg::Set(name, if on { "Enabled" } else { "Disabled" }.to_string())),
            )
        } else {
            let choices = a
                .choices
                .iter()
                .zip(&a.labels)
                .map(|(c, label)| (label.as_str(), c == current, idle.then(|| Msg::Set(a.name, c.clone()))))
                .collect();
            ui::select(choices, Length::Fixed(220.0))
        };
        // The symbol, the label with its help under it (UI.md), the control.
        let info = row![
            container(ui::icon(k.glyph, 18.0)).width(26).center_x(26),
            ui::labelled(text(k.label).size(14).color(style::FG), k.help),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        container(row![info, control].spacing(16).align_y(Alignment::Center))
            .padding([10, 14])
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_choices() {
        assert_eq!(parse_choices("Disabled;Enabled;\n"), vec!["Disabled", "Enabled"]);
        assert_eq!(parse_choices(""), Vec::<String>::new());
    }

    #[test]
    fn names_the_values() {
        assert_eq!(value_label("5s"), "5 s");
        assert_eq!(value_label("15m"), "15 min");
        assert_eq!(value_label("Never"), "Always on");
        assert_eq!(value_label("PrimAcUse"), "Mostly on the charger");
        assert_eq!(value_label("Custom"), "Custom");
    }

    #[test]
    fn two_states_make_a_switch() {
        let attr = |choices: &[&str]| Attr {
            dir: String::new(),
            name: "FnLock",
            choices: choices.iter().map(|c| c.to_string()).collect(),
            labels: Vec::new(),
            current: None,
        };
        assert!(attr(&["Disabled", "Enabled"]).is_switch());
        assert!(!attr(&["DisableStandard", "EnableSecondary"]).is_switch());
    }
}
