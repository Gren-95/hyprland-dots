//! Command line: `settings [-p|--panel <name>] [--section <title> | --setting <key>]
//! [-s|--search <text>] [--list-panels] [-h|--help]`.

use crate::schema::{CHANGED, KEYMAP, PANELS, SHORTCUTS, panel_index, section_of, setting_of};

/// Where a panel opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAt {
    /// Its top.
    Top,
    /// The key binds page of Keyboard (`-p shortcuts`).
    KeyBinds,
    /// The keyboard map page of Keyboard (`-p keymap`).
    Keymap,
    /// The changed settings at the end of About (`-p changed`).
    Changed,
    /// The Sync tab of Services (`-p sync`, once a panel of its own).
    Sync,
    /// The Default apps tab of Services (`-p apps`, once a panel).
    DefaultApps,
    /// A section, by the title its page draws (`--section`): scrolled to
    /// and outlined, on its tab of Services.
    Section(&'static str),
    /// A setting's row, by the store file of the row (`--setting`): scrolled
    /// to and outlined.
    Setting(&'static str),
}

/// Where `-p <name>` opens: the pages named after a part of a panel.
fn open_at(name: &str) -> OpenAt {
    match name {
        SHORTCUTS => OpenAt::KeyBinds,
        KEYMAP => OpenAt::Keymap,
        CHANGED => OpenAt::Changed,
        "sync" => OpenAt::Sync,
        "apps" => OpenAt::DefaultApps,
        // Power & lock's tabs.
        "idle" => OpenAt::Section("When idle"),
        "firmware" => OpenAt::Section("Firmware"),
        _ => OpenAt::Top,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Open the window on this panel (index into PANELS) at `at`, with this
    /// text in the search field.
    Open {
        panel: usize,
        search: String,
        at: OpenAt,
    },
    ListPanels,
    /// Print the panels, sections and settings as JSON (the web demo).
    Schema,
    /// Print what the shell's launcher can open, as JSON (index.rs).
    Index,
    /// Print every setting, or one.
    Get(Option<String>),
    /// Change one setting.
    Set(String, String),
    /// Write every setting to a file.
    Export(String),
    /// Read settings back from a file, after showing what changes.
    Import(String),
    Help,
}

pub fn usage() -> String {
    let names: Vec<_> = PANELS.iter().map(|p| p.id).collect();
    format!(
        "Usage: settings [-p|--panel <name>] [--section <title> | --setting <key>]\n\
         \x20               [-s|--search <text>] [--list-panels] [-h|--help]\n\
         \x20      settings get [key]\n\
         \x20      settings schema | settings index\n\
         \x20      settings set <key> <value>\n\
         \x20      settings export <file> | settings import <file>\n\n\
         Opens the settings app, on the given panel if one is named, or with\n\
         the settings matching a search. --section and --setting scroll to a\n\
         section (by its title) or a setting (by its key, as get lists them)\n\
         and outline it; without -p, the panel that has it opens. get prints\n\
         settings as key and value, set changes one (true/false, a number, one\n\
         of the choices, or JSON). schema prints every panel, section and\n\
         setting as JSON (the web demo); index prints the panels, sections and\n\
         settings the shell's launcher opens, as JSON.\n\
         export writes every setting (shell, Hyprland, default apps) to a\n\
         file; import lists what it would change and asks first.\n\
         Panels: {}, {SHORTCUTS} (the key binds, in Keyboard), {KEYMAP} (the\n\
         keyboard map, in Keyboard), {CHANGED} (the\n\
         changed settings, in About)\n",
        names.join(", ")
    )
}

/// Parse the arguments after the program name.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut panel = None;
    let mut at = OpenAt::Top;
    let mut search = String::new();
    let mut target = None;
    let mut args = args.into_iter().peekable();
    match args.peek().map(String::as_str) {
        Some("get") => {
            args.next();
            let key = args.next();
            return match args.next() {
                Some(extra) => Err(format!("get takes one key, got also {extra}")),
                None => Ok(Command::Get(key)),
            };
        }
        Some(verb @ ("export" | "import")) => {
            let verb = verb.to_string();
            args.next();
            let (Some(file), None) = (args.next(), args.next()) else {
                return Err(format!("{verb} needs one file"));
            };
            return Ok(if verb == "export" {
                Command::Export(file)
            } else {
                Command::Import(file)
            });
        }
        Some(verb @ ("schema" | "index")) => {
            let command = if verb == "schema" {
                Command::Schema
            } else {
                Command::Index
            };
            let verb = verb.to_string();
            args.next();
            return match args.next() {
                Some(extra) => Err(format!("{verb} takes no arguments, got {extra}")),
                None => Ok(command),
            };
        }
        Some("set") => {
            args.next();
            let (Some(key), Some(value), None) = (args.next(), args.next(), args.next()) else {
                return Err("set needs a key and a value".into());
            };
            return Ok(Command::Set(key, value));
        }
        _ => {}
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--list-panels" => return Ok(Command::ListPanels),
            "-s" | "--search" => {
                search = args
                    .next()
                    .ok_or_else(|| format!("{arg} needs the text to search for"))?
            }
            "-p" | "--panel" => {
                let name = args.next().ok_or_else(|| format!("{arg} needs a panel name"))?;
                panel = Some(find_panel(&name)?);
                at = open_at(&name);
            }
            "--section" | "--setting" => {
                let what = args.next().ok_or_else(|| format!("{arg} needs a {}", &arg[2..]))?;
                target = set_target(target, Target::new(&arg, what))?;
            }
            _ => {
                if let Some(name) = arg.strip_prefix("--panel=") {
                    panel = Some(find_panel(name)?);
                    at = open_at(name);
                } else if let Some(text) = arg.strip_prefix("--search=") {
                    search = text.to_string();
                } else if let Some((flag, what)) = arg
                    .split_once('=')
                    .filter(|(f, _)| *f == "--section" || *f == "--setting")
                {
                    target = set_target(target, Target::new(flag, what.to_string()))?;
                } else {
                    return Err(format!("unknown argument: {arg}"));
                }
            }
        }
    }
    if let Some(target) = target {
        let (found, place) = target.find(panel)?;
        return Ok(Command::Open {
            panel: found,
            search,
            at: place,
        });
    }
    Ok(Command::Open {
        panel: panel.unwrap_or(0),
        search,
        at,
    })
}

/// A section or setting asked for, before its panel is known.
enum Target {
    Section(String),
    Setting(String),
}

impl Target {
    fn new(flag: &str, what: String) -> Target {
        if flag == "--section" {
            Target::Section(what)
        } else {
            Target::Setting(what)
        }
    }

    /// The panel it is on (the one named, or the first that has it) and
    /// where that panel opens.
    fn find(&self, named: Option<usize>) -> Result<(usize, OpenAt), String> {
        let at = |i: usize| match self {
            Target::Section(title) => section_of(&PANELS[i], title).map(OpenAt::Section),
            Target::Setting(key) => setting_of(&PANELS[i], key).map(|s| OpenAt::Setting(s.file)),
        };
        let found = match named {
            Some(i) => at(i).map(|place| (i, place)),
            None => (0..PANELS.len()).find_map(|i| at(i).map(|place| (i, place))),
        };
        found.ok_or_else(|| match (self, named) {
            (Target::Section(t), Some(i)) => format!("no section {t:?} in {}", PANELS[i].id),
            (Target::Setting(k), Some(i)) => format!("no setting {k} in {}", PANELS[i].id),
            (Target::Section(t), None) => format!("unknown section: {t:?}"),
            (Target::Setting(k), None) => format!("unknown setting: {k} (see settings get)"),
        })
    }
}

fn set_target(old: Option<Target>, new: Target) -> Result<Option<Target>, String> {
    match old {
        Some(_) => Err("give one --section or --setting".into()),
        None => Ok(Some(new)),
    }
}

fn find_panel(name: &str) -> Result<usize, String> {
    panel_index(name).ok_or_else(|| format!("unknown panel: {name} (see --list-panels)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn opens_the_first_panel_by_default() {
        assert_eq!(
            run(&[]),
            Ok(Command::Open {
                panel: 0,
                search: String::new(),
                at: OpenAt::Top
            })
        );
    }

    #[test]
    fn opens_a_named_panel() {
        let notifications = panel_index("notifications").unwrap();
        let open = Ok(Command::Open {
            panel: notifications,
            search: String::new(),
            at: OpenAt::Top,
        });
        assert_eq!(run(&["-p", "notifications"]), open);
        assert_eq!(run(&["--panel", "notifications"]), open);
        assert_eq!(run(&["--panel=notifications"]), open);
    }

    #[test]
    fn opens_tabs_that_were_panels() {
        let services = panel_index("services").unwrap();
        for (name, at) in [("sync", OpenAt::Sync), ("apps", OpenAt::DefaultApps)] {
            assert_eq!(
                run(&["-p", name]),
                Ok(Command::Open {
                    panel: services,
                    search: String::new(),
                    at
                })
            );
        }
    }

    #[test]
    fn opens_power_tabs_that_were_panels() {
        let power = panel_index("power").unwrap();
        for (name, at) in [
            ("idle", OpenAt::Section("When idle")),
            ("firmware", OpenAt::Section("Firmware")),
            ("power", OpenAt::Top),
        ] {
            assert_eq!(
                run(&["-p", name]),
                Ok(Command::Open {
                    panel: power,
                    search: String::new(),
                    at
                })
            );
        }
    }

    #[test]
    fn parses_get_and_set() {
        assert_eq!(run(&["get"]), Ok(Command::Get(None)));
        assert_eq!(run(&["get", "bar-height"]), Ok(Command::Get(Some("bar-height".into()))));
        assert_eq!(
            run(&["set", "bar-height", "40"]),
            Ok(Command::Set("bar-height".into(), "40".into()))
        );
        assert!(run(&["set", "bar-height"]).is_err());
        assert!(run(&["set", "a", "b", "c"]).is_err());
        assert!(run(&["get", "a", "b"]).is_err());
    }

    #[test]
    fn parses_export_and_import() {
        assert_eq!(run(&["export", "a.json"]), Ok(Command::Export("a.json".into())));
        assert_eq!(run(&["import", "a.json"]), Ok(Command::Import("a.json".into())));
        assert!(run(&["export"]).is_err());
        assert!(run(&["import", "a", "b"]).is_err());
    }

    #[test]
    fn old_panel_names_still_open() {
        let clock = panel_index("datetime").unwrap();
        assert_eq!(
            run(&["-p", "weather"]),
            Ok(Command::Open {
                panel: clock,
                search: String::new(),
                at: OpenAt::Top
            })
        );
    }

    #[test]
    fn opens_the_keyboard_map() {
        assert_eq!(
            run(&["-p", "keymap"]),
            Ok(Command::Open {
                panel: panel_index("keyboard").unwrap(),
                search: String::new(),
                at: OpenAt::Keymap
            })
        );
    }

    #[test]
    fn opens_the_key_binds_page() {
        assert_eq!(
            run(&["-p", "shortcuts"]),
            Ok(Command::Open {
                panel: panel_index("keyboard").unwrap(),
                search: String::new(),
                at: OpenAt::KeyBinds
            })
        );
    }

    #[test]
    fn opens_the_changed_settings_in_about() {
        assert_eq!(
            run(&["-p", "changed"]),
            Ok(Command::Open {
                panel: panel_index("about").unwrap(),
                search: String::new(),
                at: OpenAt::Changed
            })
        );
    }

    #[test]
    fn opens_with_a_search() {
        let open = Ok(Command::Open {
            panel: 0,
            search: "volume step".to_string(),
            at: OpenAt::Top,
        });
        assert_eq!(run(&["-s", "volume step"]), open);
        assert_eq!(run(&["--search", "volume step"]), open);
        assert_eq!(run(&["--search=volume step"]), open);
    }

    #[test]
    fn opens_at_a_section_or_a_setting() {
        let services = panel_index("services").unwrap();
        let default_apps = Ok(Command::Open {
            panel: services,
            search: String::new(),
            at: OpenAt::Section("Default apps"),
        });
        assert_eq!(run(&["-p", "services", "--section", "Default apps"]), default_apps);
        assert_eq!(run(&["--section=default apps"]), default_apps, "the panel that has it");
        let launcher = panel_index("launcher").unwrap();
        // A switch of a group opens the group's row.
        assert_eq!(
            run(&["--setting", "spotlight-settings"]),
            Ok(Command::Open {
                panel: launcher,
                search: String::new(),
                at: OpenAt::Setting("spotlight-calc"),
            })
        );
        assert_eq!(
            run(&["-p", "launcher", "--setting=spotlight-cap"]),
            Ok(Command::Open {
                panel: launcher,
                search: String::new(),
                at: OpenAt::Setting("spotlight-cap"),
            })
        );
    }

    #[test]
    fn refuses_a_section_or_setting_it_does_not_have() {
        assert!(
            run(&["-p", "sound", "--section", "Default apps"])
                .unwrap_err()
                .contains("no section")
        );
        assert!(run(&["--setting", "nope"]).unwrap_err().contains("unknown setting"));
        assert!(run(&["--section", "Nope"]).unwrap_err().contains("unknown section"));
        assert!(run(&["--section"]).unwrap_err().contains("needs a section"));
        assert!(
            run(&["--section", "Default apps", "--setting", "spotlight-cap"])
                .unwrap_err()
                .contains("one --section or --setting")
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert!(run(&["-p"]).unwrap_err().contains("needs a panel name"));
        assert!(run(&["-s"]).unwrap_err().contains("needs the text"));
        assert!(
            run(&["-p", "frobnicator"])
                .unwrap_err()
                .contains("unknown panel: frobnicator")
        );
        assert!(run(&["--frobnicate"]).unwrap_err().contains("unknown argument"));
    }

    #[test]
    fn lists_panels_and_help() {
        assert_eq!(run(&["--list-panels"]), Ok(Command::ListPanels));
        assert_eq!(run(&["schema"]), Ok(Command::Schema));
        assert!(run(&["schema", "x"]).is_err());
        assert_eq!(run(&["index"]), Ok(Command::Index));
        assert!(run(&["index", "x"]).unwrap_err().contains("index takes no arguments"));
        assert_eq!(run(&["-h"]), Ok(Command::Help));
        assert!(usage().contains("notifications"));
    }
}
