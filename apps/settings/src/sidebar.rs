//! The sidebar: a search field over the list of panels. While there is text
//! in the field the list shows the search results instead: the matching
//! panels, each with its matching sections and settings under it. Clicking
//! a result opens its panel there.

use iced::widget::{Column, Space, button, column, container, row, scrollable, text, text_input, tooltip};
use iced::{Alignment, Element, Length};
use lucide_iced::bytes as ico;

use crate::app::{Layout, Message, SEARCH_ID};
use crate::schema::PANELS;
use crate::search;
use crate::style;
use crate::ui;

/// `panel` is the open panel, `query` the text in the search field.
pub fn view<'a>(panel: usize, query: &'a str, layout: Layout) -> Element<'a, Message> {
    let body: Element<'a, Message> = if layout.compact_sidebar {
        compact(panel)
    } else {
        let field = text_input("Search", query)
            .id(SEARCH_ID)
            .on_input(Message::Search)
            .padding([7, 10])
            .style(style::field);
        let list = if query.trim().is_empty() {
            panels(panel)
        } else {
            results(panel, query)
        };
        // In a narrow window the full sidebar folds back to icons from here.
        let mut title = row![text("Settings").font(style::FONT_BOLD).size(18).color(style::FG)]
            .align_y(Alignment::Center)
            .width(Length::Fill);
        if layout.narrow {
            let fold = button(glyph(ico::PANEL_LEFT_CLOSE))
                .on_press(Message::ShowSidebar(false))
                .padding([4, 0])
                .style(style::nav(false));
            title = title.push(Space::new().width(Length::Fill)).push(with_tooltip(
                fold,
                "Icons only",
                Message::ShowSidebar(false),
                None,
            ));
        }
        column![
            container(title).padding([10, 12]),
            field,
            // A thin scrollbar beside the list, not over it.
            scrollable(list.spacing(2))
                .id(crate::reveal::SIDEBAR_SCROLL)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(4).scroller_width(4).spacing(4)
                ))
                .height(Length::Fill),
        ]
        .spacing(10)
        .into()
    };
    container(body)
        .width(layout.sidebar_width)
        .height(Length::Fill)
        .padding(if layout.compact_sidebar { 6 } else { 10 })
        .style(style::sidebar)
        .into()
}

fn panel_entry<'a>(i: usize, selected: bool) -> Element<'a, Message> {
    let p = &PANELS[i];
    let entry = button(
        row![glyph(p.glyph), text(p.title).size(14)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .on_press(Message::SelectPanel(i))
    .width(Length::Fill)
    .padding([9, 12])
    .style(style::nav(selected));
    // The id lets the sidebar scroll to the open panel (reveal.rs).
    container(crate::focus::focusable(entry, Some(Message::EnterPanel(i))).id(crate::focus::nav_id(p.id)))
        .id(crate::reveal::sidebar_entry_id(p.id))
        .into()
}

fn glyph<'a>(g: crate::ui::Icon) -> Element<'a, Message> {
    container(ui::icon(g, 18.0)).width(26).center_x(26).into()
}

/// The panel list under group headers.
fn panels<'a>(open: usize) -> Column<'a, Message> {
    let mut list = column![];
    for (i, panel) in PANELS.iter().enumerate() {
        if i == 0 || PANELS[i - 1].group != panel.group {
            let top = if i == 0 { 0 } else { 12 };
            list = list.push(
                container(
                    text(panel.group.title().to_uppercase())
                        .font(style::FONT_BOLD)
                        .size(11)
                        .color(style::MUTED_DEEP),
                )
                .padding(iced::Padding {
                    top: top as f32,
                    right: 12.0,
                    bottom: 4.0,
                    left: 12.0,
                }),
            );
        }
        list = list.push(panel_entry(i, i == open));
    }
    list
}

fn results<'a>(open: usize, query: &str) -> Column<'a, Message> {
    let groups = search::search(query);
    if groups.is_empty() {
        return column![container(text("No results").size(13).color(style::MUTED_DEEP)).padding([8, 12])];
    }
    let mut list = column![];
    for group in groups {
        list = list.push(panel_entry(group.panel, group.panel == open));
        // Sections, then settings, indented under the panel name.
        for title in group.sections {
            list = list.push(result_entry(
                ui::icon(ico::LIST, 13.0),
                title,
                Message::RevealSection(group.panel, title),
            ));
        }
        for setting in group.settings {
            list = list.push(result_entry(
                Space::new().width(13).into(),
                setting.label,
                Message::Reveal(group.panel, setting.file),
            ));
        }
    }
    list
}

/// One result under its panel, past the panel's glyph: a section with the
/// list mark, a setting without.
fn result_entry<'a>(mark: Element<'a, Message>, label: &'a str, reveal: Message) -> Element<'a, Message> {
    let entry = button(row![mark, text(label).size(13)].spacing(8).align_y(Alignment::Center))
        .on_press(reveal.clone())
        .width(Length::Fill)
        .padding([6, 12])
        .style(style::nav(false));
    row![Space::new().width(26), crate::focus::focusable(entry, Some(reveal))].into()
}

/// Icons only; the first glyph opens the full sidebar, the search glyph
/// opens it with the search field.
fn compact<'a>(open: usize) -> Element<'a, Message> {
    let expand = with_tooltip(
        button(glyph(ico::PANEL_LEFT_OPEN))
            .on_press(Message::ShowSidebar(true))
            .padding([9, 12])
            .style(style::nav(false)),
        "Show the names",
        Message::ShowSidebar(true),
        None,
    );
    let search = with_tooltip(
        button(glyph(ico::SEARCH))
            .on_press(Message::FocusSearch)
            .padding([9, 12])
            .style(style::nav(false)),
        "Search (Ctrl+F)",
        Message::FocusSearch,
        None,
    );
    // Icons only: a thin line between groups instead of their headers.
    let mut entries = column![].spacing(2);
    for i in 0..PANELS.len() {
        if i > 0 && PANELS[i - 1].group != PANELS[i].group {
            entries = entries.push(
                container(
                    container(Space::new())
                        .width(Length::Fill)
                        .height(1)
                        .style(style::divider),
                )
                .padding([6, 10]),
            );
        }
        let entry = button(glyph(PANELS[i].glyph))
            .on_press(Message::SelectPanel(i))
            .padding([9, 12])
            .style(style::nav(i == open));
        let entry = with_tooltip(
            entry,
            PANELS[i].title,
            Message::EnterPanel(i),
            Some(crate::focus::nav_id(PANELS[i].id)),
        );
        // The id lets the sidebar scroll to the open panel (reveal.rs).
        entries = entries.push(container(entry).id(crate::reveal::sidebar_entry_id(PANELS[i].id)));
    }
    // The icons scroll when the window is too short for all of them.
    let entries = scrollable(entries)
        .id(crate::reveal::SIDEBAR_SCROLL)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(3).scroller_width(3).spacing(2),
        ))
        .height(Length::Fill);
    column![Space::new().height(8), expand, search, entries]
        .spacing(10)
        .into()
}

fn with_tooltip<'a>(
    content: button::Button<'a, Message>,
    tip: &'a str,
    on_key: Message,
    id: Option<iced::advanced::widget::Id>,
) -> Element<'a, Message> {
    let mut focus = crate::focus::focusable(content, Some(on_key));
    if let Some(id) = id {
        focus = focus.id(id);
    }
    tooltip(
        focus,
        container(text(tip).size(13)).padding([4, 8]).style(style::card),
        tooltip::Position::Right,
    )
    .into()
}
