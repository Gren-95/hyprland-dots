//! Scrolling a panel to one setting's row, for search results, and the
//! sidebar to the open panel's entry. iced has no "scroll to this widget",
//! so a widget operation finds where the row sits in its scrollable and the
//! scrollable is then scrolled there.

use iced::Rectangle;
use iced::Task;
use iced::Vector;
use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{Id, Operation, operate};
use iced::widget::operation::scroll_to;
use iced::widget::scrollable::AbsoluteOffset;

/// Room left above the row, so its section header stays in sight.
const MARGIN: f32 = 48.0;
/// Room left around a sidebar entry scrolled into sight.
const SIDEBAR_MARGIN: f32 = 8.0;

/// The sidebar's scrollable list of panels.
pub const SIDEBAR_SCROLL: &str = "sidebar";

/// The widget id of a panel's sidebar entry.
pub fn sidebar_entry_id(panel: &str) -> Id {
    Id::from(format!("sidebar:{panel}"))
}

/// Scroll the sidebar so the entry of `panel` is in sight; it stays put
/// when the entry already is.
pub fn show_in_sidebar<T: Send + 'static>(panel: &str) -> Task<T> {
    operate(InSight {
        scroll: Id::new(SIDEBAR_SCROLL),
        row: sidebar_entry_id(panel),
        view: None,
        row_at: None,
    })
    .then(|offset: Option<f32>| match offset {
        Some(y) => scroll_to(SIDEBAR_SCROLL, AbsoluteOffset { x: None, y: Some(y) }),
        None => Task::none(),
    })
}

/// Where the scrollable must move (an offset) so a row is in sight, from
/// the visible part's top and height and the row's top and height, all from
/// the top of the content; None when it is in sight already.
pub fn offset_to_show(view: (f32, f32), row: (f32, f32)) -> Option<f32> {
    let (view_top, view_height) = view;
    let (row_top, row_height) = row;
    if row_top - SIDEBAR_MARGIN < view_top {
        Some((row_top - SIDEBAR_MARGIN).max(0.0))
    } else if row_top + row_height + SIDEBAR_MARGIN > view_top + view_height {
        Some(row_top + row_height + SIDEBAR_MARGIN - view_height)
    } else {
        None
    }
}

/// Finds the visible part of a scrollable and a row in it.
struct InSight {
    scroll: Id,
    row: Id,
    /// The content's top on screen, the scroll offset and the visible height.
    view: Option<(f32, f32, f32)>,
    row_at: Option<Rectangle>,
}

impl Operation<Option<f32>> for InSight {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<f32>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.scroll) {
            self.view = Some((content_bounds.y, translation.y, bounds.height));
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.row) {
            self.row_at = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<Option<f32>> {
        Outcome::Some(match (self.view, self.row_at) {
            (Some((content_top, scrolled, height)), Some(row)) => {
                offset_to_show((scrolled, height), (row.y - content_top, row.height))
            }
            _ => None,
        })
    }
}

/// The widget id of a setting's row.
pub fn row_id(file: &str) -> Id {
    Id::from(format!("setting:{file}"))
}

/// The widget id of a section's header (ui::section).
pub fn section_id(title: &str) -> Id {
    Id::from(format!("section:{title}"))
}

/// Scroll the scrollable `scroll` so the row of the setting stored in `file`
/// is near its top.
pub fn reveal<T: Send + 'static>(scroll: &'static str, file: &str) -> Task<T> {
    reveal_id(scroll, row_id(file))
}

/// Scroll the scrollable `scroll` so the section titled `title` is near its top.
pub fn reveal_section<T: Send + 'static>(scroll: &'static str, title: &str) -> Task<T> {
    reveal_id(scroll, section_id(title))
}

fn reveal_id<T: Send + 'static>(scroll: &'static str, row: Id) -> Task<T> {
    operate(FindRow {
        scroll: Id::new(scroll),
        row,
        content_top: None,
        row_top: None,
    })
    .then(move |offset: Option<f32>| match offset {
        Some(y) => scroll_to(
            scroll,
            AbsoluteOffset {
                x: None,
                y: Some((y - MARGIN).max(0.0)),
            },
        ),
        None => Task::none(),
    })
}

/// Finds the row's distance from the top of the scrollable's content.
struct FindRow {
    scroll: Id,
    row: Id,
    content_top: Option<f32>,
    row_top: Option<f32>,
}

impl Operation<Option<f32>> for FindRow {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<f32>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.scroll) {
            self.content_top = Some(content_bounds.y);
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.row) {
            self.row_top = Some(bounds.y);
        }
    }

    fn finish(&self) -> Outcome<Option<f32>> {
        Outcome::Some(match (self.content_top, self.row_top) {
            (Some(content), Some(row)) => Some(row - content),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolls_only_to_bring_a_row_in_sight() {
        // Visible: 100 to 400. A row at 200 stays; one at 40 or at 420 moves.
        assert_eq!(offset_to_show((100.0, 300.0), (200.0, 36.0)), None);
        assert_eq!(offset_to_show((100.0, 300.0), (40.0, 36.0)), Some(32.0));
        assert_eq!(offset_to_show((100.0, 300.0), (420.0, 36.0)), Some(164.0));
        assert_eq!(offset_to_show((0.0, 300.0), (2.0, 36.0)), Some(0.0));
    }
}
