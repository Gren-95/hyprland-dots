//! Quick jump (Ctrl+L or Ctrl+R): a search box over the app, like the
//! shell's launcher. Typing finds panels, sections and settings (search.rs);
//! Up and Down move, Enter or a click goes there, Escape or a click outside
//! closes it. With nothing typed it lists the panels.

use iced::widget::{Column, button, column, container, row, text, text_input};
use iced::{Alignment, Element, Length};
use lucide_iced::bytes as ico;

use crate::app::Message;
use crate::schema::PANELS;
use crate::search;
use crate::style;
use crate::ui;

/// The search field's id, focused when the box opens.
pub const INPUT_ID: &str = "palette";
/// Results shown at most.
const SHOWN: usize = 10;

/// Where a result goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    Panel(usize),
    Section(usize, &'static str),
    /// A panel, a setting's file and its label.
    Setting(usize, &'static str, &'static str),
}

impl Target {
    fn panel(self) -> usize {
        match self {
            Target::Panel(p) | Target::Section(p, _) | Target::Setting(p, _, _) => p,
        }
    }

    /// The app message that opens the target.
    pub fn message(self) -> Message {
        match self {
            Target::Panel(p) => Message::SelectPanel(p),
            Target::Section(p, title) => Message::RevealSection(p, title),
            Target::Setting(p, file, _) => Message::Reveal(p, file),
        }
    }
}

/// The open box: the text typed and the highlighted result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Palette {
    pub query: String,
    pub selected: usize,
}

/// The results for `query`, at most SHOWN: each matching panel, then its
/// matching sections and settings; every panel when nothing is typed.
pub fn targets(query: &str) -> Vec<Target> {
    let all: Vec<Target> = if query.trim().is_empty() {
        (0..PANELS.len()).map(Target::Panel).collect()
    } else {
        search::search(query)
            .into_iter()
            .flat_map(|group| {
                let p = group.panel;
                std::iter::once(Target::Panel(p))
                    .chain(group.sections.into_iter().map(move |t| Target::Section(p, t)))
                    .chain(
                        group
                            .settings
                            .into_iter()
                            .map(move |s| Target::Setting(p, s.file, s.label)),
                    )
            })
            .collect()
    };
    all.into_iter().take(SHOWN).collect()
}

impl Palette {
    /// Move the highlight by `step`, around the ends.
    pub fn step(&mut self, step: i32) {
        let count = targets(&self.query).len().max(1) as i32;
        self.selected = (self.selected as i32 + step).rem_euclid(count) as usize;
    }

    pub fn view(&self) -> Element<'_, Message> {
        let field = text_input("Go to a panel or setting", &self.query)
            .id(INPUT_ID)
            .on_input(Message::PaletteQuery)
            .on_submit(Message::PaletteGo(self.selected))
            .padding([10, 12])
            .size(15)
            .style(style::field);
        let found = targets(&self.query);
        let list: Column<'_, Message> = if found.is_empty() {
            column![container(text("Nothing found").size(13).color(style::MUTED_DEEP)).padding([8, 12])]
        } else {
            Column::with_children(
                found
                    .into_iter()
                    .enumerate()
                    .map(|(i, t)| result(t, i == self.selected, i)),
            )
            .spacing(2)
        };
        column![field, list].spacing(10).width(Length::Fill).into()
    }
}

/// One result: the panel's symbol, what it is, and the panel it is on.
fn result<'a>(target: Target, selected: bool, index: usize) -> Element<'a, Message> {
    let panel = &PANELS[target.panel()];
    let (glyph, title, place) = match target {
        Target::Panel(_) => (panel.glyph, panel.title, String::new()),
        Target::Section(_, title) => (ico::LIST, title, panel.title.to_string()),
        Target::Setting(_, _, label) => (panel.glyph, label, panel.title.to_string()),
    };
    let line = row![
        container(ui::icon(glyph, 16.0)).width(24).center_x(24),
        ui::labelled(text(title).size(14).color(style::FG), place),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    button(line)
        .on_press(Message::PaletteGo(index))
        .padding([6, 10])
        .width(Length::Fill)
        .style(style::nav(selected))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_panels_then_what_matches() {
        assert_eq!(targets("").len(), PANELS.len().min(SHOWN));
        assert!(matches!(targets("")[0], Target::Panel(0)));
        let sound = crate::schema::panel_index("sound").unwrap();
        let found = targets("alert volume");
        assert!(found.contains(&Target::Setting(sound, "alert-volume", "Alert volume")));
        assert!(targets("zzzz no such thing").is_empty());
    }

    #[test]
    fn moves_around_the_ends() {
        let mut p = Palette::default();
        p.step(-1);
        assert_eq!(p.selected, targets("").len() - 1);
        p.step(1);
        assert_eq!(p.selected, 0);
    }
}
