//! Settings search: which panels, sections and settings match the text
//! typed in the sidebar search field. Like GNOME Settings, the sidebar then
//! lists the matching panels, each with the sections and settings that
//! match under it.

use crate::schema::{Control, PANELS, PARTS, Panel, Section, Setting};

/// One panel in the results.
pub struct PanelMatches {
    pub panel: usize,
    /// Section titles that match (schema sections and the parts pages build
    /// themselves), in panel order.
    pub sections: Vec<&'static str>,
    /// The settings that match, in panel order. A setting whose whole
    /// section matches is left to its section.
    pub settings: Vec<&'static Setting>,
}

fn contains_all(haystack: &str, query: &str) -> bool {
    let haystack = haystack.to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

/// A setting's own words: label, help text and choice labels.
fn own_text(setting: &Setting) -> String {
    let mut haystack = format!("{} {}", setting.label, setting.help);
    match setting.control {
        Control::Choice(options) => options.iter().for_each(|(_, label)| {
            haystack.push(' ');
            haystack.push_str(label);
        }),
        Control::Flags(flags) => flags.iter().for_each(|(_, label)| {
            haystack.push(' ');
            haystack.push_str(label);
        }),
        Control::Toggles(toggles) => toggles.iter().for_each(|t| {
            haystack.push(' ');
            haystack.push_str(t.label);
        }),
        Control::NumberChoice(options) => options.iter().for_each(|(_, label)| {
            haystack.push(' ');
            haystack.push_str(label);
        }),
        Control::Pair { options, .. } => options.iter().for_each(|(_, label)| {
            haystack.push(' ');
            haystack.push_str(label);
        }),
        _ => {}
    }
    haystack
}

/// Every word of the query appears (case-insensitive) in the setting's own
/// words, its section title or its panel title, and at least one in its own
/// words: "bar height" finds the bar's height, "notif" does not list every
/// setting of Notifications.
pub fn matches(query: &str, panel: &Panel, section: &Section, setting: &Setting) -> bool {
    let own = own_text(setting).to_lowercase();
    let all = format!("{own} {} {}", section.title, panel.title);
    contains_all(&all, query) && query.split_whitespace().any(|w| own.contains(&w.to_lowercase()))
}

/// Matching panels in sidebar order; panels without a match are left out.
/// An empty query matches nothing.
pub fn search(query: &str) -> Vec<PanelMatches> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    PANELS
        .iter()
        .enumerate()
        .filter_map(|(i, panel)| {
            let own = contains_all(&format!("{} {} {}", panel.title, panel.id, panel.keywords), query);
            let schema_sections = panel
                .sections
                .iter()
                .filter(|s| contains_all(s.title, query))
                .map(|s| s.title);
            let parts = PARTS
                .iter()
                .filter(|p| p.panel == panel.id && contains_all(&format!("{} {}", p.title, p.words), query))
                .map(|p| p.title);
            let sections: Vec<&'static str> = schema_sections.chain(parts).collect();
            let settings: Vec<&'static Setting> = panel
                .sections
                .iter()
                .filter(|section| !contains_all(section.title, query))
                .flat_map(|section| {
                    section
                        .settings
                        .iter()
                        .filter(|s| crate::hardware::has(s.file) && matches(query, panel, section, s))
                })
                .collect();
            (own || !sections.is_empty() || !settings.is_empty()).then_some(PanelMatches {
                panel: i,
                sections,
                settings,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(query: &str) -> Vec<&'static str> {
        search(query)
            .iter()
            .flat_map(|m| m.settings.iter().map(|s| s.file))
            .collect()
    }

    #[test]
    fn empty_query_finds_nothing() {
        assert!(search("").is_empty());
        assert!(search("   ").is_empty());
    }

    #[test]
    fn finds_by_label_case_insensitive() {
        assert!(files("ACCENT").contains(&"accent-primary"));
        assert!(files("24-hour").contains(&"clock-24h"));
    }

    #[test]
    fn finds_by_help_section_and_choice_labels() {
        assert!(files("°F").contains(&"weather-fahrenheit"));
        // A whole section title lists the section, not each of its settings.
        assert!(
            search("auto-dismiss")
                .iter()
                .any(|m| m.sections.contains(&"Auto-dismiss"))
        );
        assert!(files("top right").contains(&"toast-position"));
        assert!(files("vpn").contains(&"event-toasts.json"));
    }

    #[test]
    fn every_word_must_match() {
        let found = files("volume step");
        assert!(found.contains(&"volume-step"));
        assert!(!found.contains(&"osd-duration"));
        assert!(files("volume nonsenseword").is_empty());
    }

    #[test]
    fn a_panel_name_alone_does_not_list_its_settings() {
        let groups = search("notif");
        assert_eq!(groups.len(), 1);
        assert_eq!(PANELS[groups[0].panel].id, "notifications");
        // Words from the panel name and a setting together find the setting.
        let found = files("bar height");
        assert_eq!(found, ["bar-height"]);
    }

    #[test]
    fn lists_matching_sections_under_their_panel() {
        let groups = search("fingerprint");
        let users = groups.iter().find(|m| PANELS[m.panel].id == "users").unwrap();
        assert_eq!(users.sections, ["Fingerprint"]);
        // A schema section stands for its settings.
        let night = search("night light");
        let displays = night.iter().find(|m| PANELS[m.panel].id == "displays").unwrap();
        assert!(displays.sections.contains(&"Night light"));
        assert!(!displays.settings.iter().any(|s| s.file == "night-temperature"));
        // Words a part is known by.
        let docker = search("docker");
        assert!(docker.iter().any(|m| m.sections.contains(&"Optional services")));
    }

    #[test]
    fn every_part_names_a_panel() {
        for p in PARTS {
            assert!(PANELS.iter().any(|panel| panel.id == p.panel), "{}", p.panel);
        }
    }

    /// A part's title is the header a page draws, or a search result could
    /// not scroll to it: each must appear as a string in the page code.
    #[test]
    fn every_part_title_is_drawn_somewhere() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut code = String::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.extension().is_some_and(|e| e == "rs") && name != "schema.rs" {
                code.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
        for p in PARTS {
            assert!(
                code.contains(&format!("\"{}\"", p.title)),
                "no section drawn as {:?}",
                p.title
            );
        }
    }

    #[test]
    fn finds_panels_by_keyword() {
        let ids: Vec<_> = search("wifi").iter().map(|m| PANELS[m.panel].id).collect();
        assert_eq!(ids, ["network"]);
        let ids: Vec<_> = search("airpods").iter().map(|m| PANELS[m.panel].id).collect();
        assert_eq!(ids, ["bluetooth"]);
        let ids: Vec<_> = search("headphones").iter().map(|m| PANELS[m.panel].id).collect();
        assert_eq!(ids, ["bluetooth", "sound"]);
    }

    #[test]
    fn groups_by_panel_in_order() {
        let groups = search("width");
        let panels: Vec<_> = groups.iter().map(|m| PANELS[m.panel].id).collect();
        assert_eq!(panels, ["bar", "notifications"]);
    }
}
