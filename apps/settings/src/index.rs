//! `settings index`: what the shell's launcher can open in this app, as
//! JSON. Each panel, each section (settings sections and the parts pages
//! build themselves) and each setting, with where it is, more words it is
//! found by and the arguments that open the app on it. The launcher ranks
//! them itself (LauncherRank.js) and runs `settings <args>` for the one
//! picked.

use serde_json::{Value as Json, json};

use crate::schema::{Control, PANELS, PARTS, Panel, Section, Setting};

/// One thing the launcher can open.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// "panel", "section" or "setting".
    pub kind: &'static str,
    pub title: &'static str,
    /// Where it is: "Settings" for a panel, its panel's title for a section,
    /// the panel and section for a setting.
    pub place: String,
    /// More words it is found by: a panel's keywords, a part's words, a
    /// setting's choices.
    pub words: String,
    /// The arguments that open the app on it.
    pub args: Vec<String>,
}

fn args(panel: &Panel, flag: Option<(&str, &str)>) -> Vec<String> {
    let mut out = vec!["-p".to_string(), panel.id.to_string()];
    if let Some((flag, what)) = flag {
        out.extend([flag.to_string(), what.to_string()]);
    }
    out
}

/// The labels of a setting's choices, the words it is also found by.
fn choices(setting: &Setting) -> String {
    let labels: Vec<&str> = match setting.control {
        Control::Choice(list) | Control::Flags(list) => list.iter().map(|(_, label)| *label).collect(),
        Control::NumberChoice(list) => list.iter().map(|(_, label)| *label).collect(),
        Control::Pair { options, .. } => options.iter().map(|(_, label)| *label).collect(),
        _ => Vec::new(),
    };
    labels.join(" ")
}

/// A setting's entries: one, or one per switch of a group of them (the
/// group's label, like "Also show", says little on its own).
fn settings(panel: &Panel, section: &Section) -> Vec<Entry> {
    let place = format!("{} · {}", panel.title, section.title);
    section
        .settings
        .iter()
        .filter(|s| crate::hardware::has(s.file))
        .flat_map(|s| match s.control {
            Control::Toggles(toggles) => toggles.iter().map(|t| (t.label, t.file, String::new())).collect(),
            _ => vec![(s.label, s.file, choices(s))],
        })
        .map(|(title, file, words)| Entry {
            kind: "setting",
            title,
            place: place.clone(),
            words,
            args: args(panel, Some(("--setting", file))),
        })
        .collect()
}

/// Every entry, panel by panel in sidebar order.
pub fn entries() -> Vec<Entry> {
    PANELS
        .iter()
        .flat_map(|panel| {
            let own = Entry {
                kind: "panel",
                title: panel.title,
                place: "Settings".to_string(),
                words: panel.keywords.to_string(),
                args: args(panel, None),
            };
            let section = |title: &'static str, words: &str| Entry {
                kind: "section",
                title,
                place: panel.title.to_string(),
                words: words.to_string(),
                args: args(panel, Some(("--section", title))),
            };
            let sections = panel.sections.iter().map(move |s| section(s.title, ""));
            let parts = PARTS
                .iter()
                .filter(|p| p.panel == panel.id)
                .map(move |p| section(p.title, p.words));
            let settings = panel.sections.iter().flat_map(|s| settings(panel, s));
            std::iter::once(own).chain(sections).chain(parts).chain(settings)
        })
        .collect()
}

/// The entries as a JSON array.
pub fn json() -> String {
    let list: Vec<Json> = entries()
        .into_iter()
        .map(|e| json!({"kind": e.kind, "title": e.title, "place": e.place, "words": e.words, "args": e.args}))
        .collect();
    Json::Array(list).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Command, OpenAt, parse};
    use crate::schema::panel_index;

    fn find(title: &str) -> Entry {
        entries().into_iter().find(|e| e.title == title).unwrap()
    }

    #[test]
    fn default_apps_open_on_their_tab() {
        let entry = find("Default apps");
        assert_eq!(entry.kind, "section");
        assert_eq!(entry.place, "Services");
        assert_eq!(entry.args, ["-p", "services", "--section", "Default apps"]);
        assert!(entry.words.contains("browser"));
    }

    #[test]
    fn panels_sections_and_switches_of_a_group_are_listed() {
        let sound = find("Sound");
        assert_eq!((sound.kind, sound.place.as_str()), ("panel", "Settings"));
        let calculator = find("Calculator");
        assert_eq!(calculator.place, "Launcher & clipboard · Launcher");
        assert_eq!(calculator.args, ["-p", "launcher", "--setting", "spotlight-calc"]);
        assert!(entries().iter().all(|e| e.title != "Also show"));
        assert!(find("File type").words.contains("JPEG"));
    }

    /// The launcher runs `settings <args>`: each one has to open the app
    /// where the entry says.
    #[test]
    fn every_entry_opens_where_it_says() {
        for entry in entries() {
            let Ok(Command::Open { panel, at, .. }) = parse(entry.args.clone()) else {
                panic!("{:?} does not open", entry.args);
            };
            assert_eq!(Some(panel), panel_index(&entry.args[1]), "{entry:?}");
            match entry.kind {
                "panel" => assert_eq!(at, OpenAt::Top),
                "section" => assert_eq!(at, OpenAt::Section(entry.title)),
                _ => assert!(matches!(at, OpenAt::Setting(_)), "{entry:?}"),
            }
        }
    }

    #[test]
    fn prints_a_json_array() {
        let list: Json = serde_json::from_str(&json()).unwrap();
        let list = list.as_array().unwrap();
        assert_eq!(list.len(), entries().len());
        assert!(list.iter().all(|e| e["args"].as_array().is_some_and(|a| a.len() >= 2)));
    }
}
