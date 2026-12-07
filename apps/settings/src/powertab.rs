//! The Power & lock panel's tabs (UI.md: big panels use tabs): which tab
//! each of its sections is on, and the tab a search result or `-p` opens.

use crate::args::OpenAt;
use crate::schema::PANELS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerTab {
    Battery,
    Idle,
    Lock,
    Firmware,
}

impl PowerTab {
    pub const ALL: [PowerTab; 4] = [PowerTab::Battery, PowerTab::Idle, PowerTab::Lock, PowerTab::Firmware];

    pub fn label(self) -> &'static str {
        match self {
            PowerTab::Battery => "Battery",
            PowerTab::Idle => "Idle & sleep",
            PowerTab::Lock => "Lock screen",
            PowerTab::Firmware => "Firmware",
        }
    }

    /// The tab that draws a section, by its title: the panel's settings
    /// sections and the parts its page builds (schema.rs PARTS).
    pub fn of_section(title: &str) -> Option<PowerTab> {
        match title {
            "Battery health" | "Power mode" | "Low battery" => Some(PowerTab::Battery),
            "Stay awake" | "When idle" | "Lid" => Some(PowerTab::Idle),
            "Lock screen" | "Background" | "Locking" => Some(PowerTab::Lock),
            "Firmware" => Some(PowerTab::Firmware),
            _ => None,
        }
    }

    /// The tab a section or setting opened from search, the launcher or
    /// `--section` is on; anything else opens on Battery.
    pub fn opened_at(at: OpenAt) -> PowerTab {
        let title = match at {
            OpenAt::Section(title) => Some(title),
            OpenAt::Setting(file) => section_holding(file),
            _ => None,
        };
        title.and_then(PowerTab::of_section).unwrap_or(PowerTab::Battery)
    }
}

/// The title of the Power & lock section whose rows store `file`.
fn section_holding(file: &str) -> Option<&'static str> {
    PANELS
        .iter()
        .filter(|p| p.id == "power")
        .flat_map(|p| p.sections.iter())
        .find(|s| {
            s.settings
                .iter()
                .any(|setting| setting.files().iter().any(|(f, ..)| *f == file))
        })
        .map(|s| s.title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::PARTS;

    #[test]
    fn every_power_section_has_a_tab() {
        let power = PANELS.iter().find(|p| p.id == "power").unwrap();
        let titles = power
            .sections
            .iter()
            .map(|s| s.title)
            .chain(PARTS.iter().filter(|p| p.panel == "power").map(|p| p.title));
        for title in titles {
            assert!(PowerTab::of_section(title).is_some(), "no Power tab shows {title}");
        }
    }

    #[test]
    fn a_section_or_setting_opens_on_its_power_tab() {
        assert_eq!(PowerTab::opened_at(OpenAt::Top), PowerTab::Battery);
        assert_eq!(
            PowerTab::opened_at(OpenAt::Section("Battery health")),
            PowerTab::Battery
        );
        assert_eq!(PowerTab::opened_at(OpenAt::Section("When idle")), PowerTab::Idle);
        assert_eq!(PowerTab::opened_at(OpenAt::Section("Lid")), PowerTab::Idle);
        assert_eq!(PowerTab::opened_at(OpenAt::Section("Lock screen")), PowerTab::Lock);
        assert_eq!(PowerTab::opened_at(OpenAt::Section("Locking")), PowerTab::Lock);
        assert_eq!(PowerTab::opened_at(OpenAt::Section("Firmware")), PowerTab::Firmware);
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("power-on-ac")), PowerTab::Battery);
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("idle-stay-awake")), PowerTab::Idle);
        // A switch of a group opens where its group's row is.
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("idle-hold-claude")), PowerTab::Idle);
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("lock-fingerprint")), PowerTab::Lock);
        // Moved here from Appearance.
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("lock-background")), PowerTab::Lock);
        assert_eq!(PowerTab::opened_at(OpenAt::Setting("lock-picture")), PowerTab::Lock);
    }
}
