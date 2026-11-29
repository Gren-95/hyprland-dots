//! The monitor layout at the top of the Displays panel: every monitor in use
//! as a tile at its place in Hyprland's layout, drawn to scale. A click picks
//! a monitor; with several, a drag moves one, and on release it snaps against
//! the edge of another (`snap`), lining up with its edges when close.

use iced::widget::{Space, column, container, mouse_area, pin, responsive, stack, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Size, Theme, border, mouse};
use lucide_iced::bytes as ico;

use crate::focus::focusable;
use crate::style;
use crate::ui;

/// Height of the layout area.
const HEIGHT: f32 = 210.0;
/// Room around the tiles inside the area.
const PADDING: f32 = 28.0;
/// Edges this close (logical pixels) line up when a tile snaps.
const ALIGN_WITHIN: f64 = 64.0;
/// A snapped tile shares at least this much of an edge with its neighbour.
const MIN_SHARED: f64 = 48.0;
/// A press that moves less than this (logical pixels) is a click.
const DRAG_FROM: f64 = 8.0;

/// A monitor's place in Hyprland's layout, in logical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub output: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Tile {
    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }

    fn at(&self, x: f64, y: f64) -> Tile {
        Tile { x, y, ..self.clone() }
    }

    fn overlaps(&self, other: &Tile) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
}

/// A tile with what it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub tile: Tile,
    /// "Built-in display", "DELL U2720Q".
    pub title: String,
    /// "1920 × 1200".
    pub detail: String,
    pub builtin: bool,
}

/// A tile being dragged.
#[derive(Debug, Clone, PartialEq)]
pub struct Drag {
    pub output: String,
    /// Where it was grabbed, from its top left corner.
    pub grab: (f64, f64),
    /// Its top left corner now.
    pub at: (f64, f64),
    /// Moved far enough to be a drag rather than a click.
    pub moved: bool,
}

impl Drag {
    /// Follows the pointer at `cursor`.
    pub fn follow(&mut self, cursor: (f64, f64), start: (f64, f64)) {
        self.at = (cursor.0 - self.grab.0, cursor.1 - self.grab.1);
        if (self.at.0 - start.0).hypot(self.at.1 - start.1) >= DRAG_FROM {
            self.moved = true;
        }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    /// The pointer, in logical pixels.
    Hover(f64, f64),
    Grab(String),
    /// Picked from the keyboard.
    Pick(String),
    Drop,
    Leave,
}

/// `value` moved to the closest of `targets` within ALIGN_WITHIN.
fn align(value: f64, targets: &[f64]) -> f64 {
    targets
        .iter()
        .map(|t| (t, (t - value).abs()))
        .filter(|(_, d)| *d <= ALIGN_WITHIN)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(value, |(t, _)| *t)
}

/// `value` kept between `low` and `high`, or `low` when the range is empty.
fn between(value: f64, low: f64, high: f64) -> f64 {
    if high < low { low } else { value.clamp(low, high) }
}

/// Where `moving`, dropped with its top left corner at (x, y), lands: against
/// an edge of one of `others`, the closest such place to (x, y) that
/// overlaps none of them, in whole pixels. With no others it stays.
pub fn snap(moving: &Tile, x: f64, y: f64, others: &[Tile]) -> (i64, i64) {
    let (w, h) = (moving.width, moving.height);
    let mut places: Vec<(f64, f64)> = Vec::new();
    for o in others {
        // Beside it, sharing part of its left or right edge.
        let shared = MIN_SHARED.min(h).min(o.height);
        let beside_y = between(y, o.y - h + shared, o.bottom() - shared);
        let beside_y = align(beside_y, &[o.y, o.bottom() - h, o.y + (o.height - h) / 2.0]);
        places.push((o.x - w, beside_y));
        places.push((o.right(), beside_y));
        // Above or below it, sharing part of its top or bottom edge.
        let shared = MIN_SHARED.min(w).min(o.width);
        let over_x = between(x, o.x - w + shared, o.right() - shared);
        let over_x = align(over_x, &[o.x, o.right() - w, o.x + (o.width - w) / 2.0]);
        places.push((over_x, o.y - h));
        places.push((over_x, o.bottom()));
    }
    places
        .into_iter()
        .filter(|(px, py)| others.iter().all(|o| !moving.at(*px, *py).overlaps(o)))
        .min_by(|a, b| (a.0 - x).hypot(a.1 - y).total_cmp(&(b.0 - x).hypot(b.1 - y)))
        .map_or((x.round() as i64, y.round() as i64), |(px, py)| {
            (px.round() as i64, py.round() as i64)
        })
}

/// The smallest box around `tiles`: (x, y, width, height).
fn bounds(tiles: &[Placed]) -> (f64, f64, f64, f64) {
    let left = tiles.iter().map(|p| p.tile.x).fold(f64::INFINITY, f64::min);
    let top = tiles.iter().map(|p| p.tile.y).fold(f64::INFINITY, f64::min);
    let right = tiles.iter().map(|p| p.tile.right()).fold(f64::NEG_INFINITY, f64::max);
    let bottom = tiles.iter().map(|p| p.tile.bottom()).fold(f64::NEG_INFINITY, f64::max);
    (left, top, (right - left).max(1.0), (bottom - top).max(1.0))
}

/// From logical pixels to the area's: (scale, offset x, offset y), the
/// tiles centred.
fn fit(tiles: &[Placed], area: Size) -> (f64, f64, f64) {
    let (left, top, width, height) = bounds(tiles);
    let room_w = f64::from(area.width - 2.0 * PADDING).max(1.0);
    let room_h = f64::from(area.height - 2.0 * PADDING).max(1.0);
    let scale = (room_w / width).min(room_h / height);
    let offset_x = (f64::from(area.width) - width * scale) / 2.0 - left * scale;
    let offset_y = (f64::from(area.height) - height * scale) / 2.0 - top * scale;
    (scale, offset_x, offset_y)
}

fn tile_style(selected: bool, lifted: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let accent = theme.palette().primary;
        let (background, edge, width) = match (selected, lifted) {
            (_, true) => (Color { a: 0.28, ..accent }, accent, 2.0),
            (true, false) => (Color { a: 0.16, ..accent }, accent, 2.0),
            (false, false) => (style::BG_ACTIVE, style::BORDER, 1.0),
        };
        container::Style {
            background: Some(Background::Color(background)),
            border: Border {
                color: edge,
                width,
                radius: border::radius(8.0),
            },
            text_color: Some(style::FG),
            ..container::Style::default()
        }
    }
}

/// Where the dragged tile will land.
fn ghost_style(theme: &Theme) -> container::Style {
    let accent = theme.palette().primary;
    container::Style {
        background: Some(Background::Color(Color { a: 0.08, ..accent })),
        border: Border {
            color: Color { a: 0.55, ..accent },
            width: 1.0,
            radius: border::radius(8.0),
        },
        ..container::Style::default()
    }
}

fn area_style(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(style::BG_DEEP)),
        border: Border {
            color: style::BORDER_SUBTLE,
            width: 1.0,
            radius: border::radius(10.0),
        },
        ..container::Style::default()
    }
}

/// One tile's face: its symbol, title and resolution, as room allows.
fn face<'a>(p: &'a Placed, size: Size) -> Element<'a, Event> {
    let glyph = if p.builtin { ico::LAPTOP } else { ico::MONITOR };
    let mut content = column![].spacing(2).align_x(Alignment::Center);
    if size.height >= 76.0 {
        content = content.push(ui::icon(glyph, 18.0));
    }
    content = content.push(text(p.title.as_str()).size(13).font(style::FONT_BOLD));
    if size.height >= 48.0 {
        content = content.push(text(p.detail.as_str()).size(11).color(style::FG_MUTED));
    }
    container(content)
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .center_x(Length::Fixed(size.width))
        .center_y(Length::Fixed(size.height))
        .clip(true)
        .into()
}

/// The layout area. `movable` lets tiles be dragged.
pub fn view<'a>(tiles: &'a [Placed], selected: &'a str, drag: Option<&'a Drag>, movable: bool) -> Element<'a, Event> {
    let area = responsive(move |area| {
        if tiles.is_empty() {
            return Space::new().into();
        }
        let (scale, offset_x, offset_y) = fit(tiles, area);
        let to_area = |x: f64, y: f64| Point::new((offset_x + x * scale) as f32, (offset_y + y * scale) as f32);
        let to_size = |t: &Tile| Size::new((t.width * scale) as f32, (t.height * scale) as f32);
        let mut layers: Vec<Element<'a, Event>> = vec![Space::new().width(Length::Fill).height(Length::Fill).into()];
        let dragged = drag.filter(|d| d.moved);
        if let Some(d) = dragged
            && let Some(p) = tiles.iter().find(|p| p.tile.output == d.output)
        {
            let others: Vec<Tile> = tiles
                .iter()
                .filter(|o| o.tile.output != d.output)
                .map(|o| o.tile.clone())
                .collect();
            let (x, y) = snap(&p.tile, d.at.0, d.at.1, &others);
            let size = to_size(&p.tile);
            let ghost = container(Space::new())
                .width(Length::Fixed(size.width))
                .height(Length::Fixed(size.height))
                .style(ghost_style);
            layers.push(pin(ghost).position(to_area(x as f64, y as f64)).into());
        }
        // The dragged tile last, so it is drawn over the others.
        let mut order: Vec<&Placed> = tiles.iter().collect();
        order.sort_by_key(|p| dragged.is_some_and(|d| d.output == p.tile.output));
        for p in order {
            let lifted = dragged.is_some_and(|d| d.output == p.tile.output);
            let (x, y) = match dragged {
                Some(d) if lifted => d.at,
                _ => (p.tile.x, p.tile.y),
            };
            let size = to_size(&p.tile);
            let is_selected = p.tile.output == selected;
            let tile = container(face(p, size)).style(tile_style(is_selected, lifted));
            let tile = mouse_area(tile)
                .on_press(Event::Grab(p.tile.output.clone()))
                .interaction(if movable {
                    mouse::Interaction::Grab
                } else {
                    mouse::Interaction::Pointer
                });
            let tile = focusable(tile, Some(Event::Pick(p.tile.output.clone())));
            layers.push(pin(tile).position(to_area(x, y)).into());
        }
        mouse_area(stack(layers).width(Length::Fill).height(Length::Fill))
            .on_move(move |at| {
                Event::Hover(
                    (f64::from(at.x) - offset_x) / scale,
                    (f64::from(at.y) - offset_y) / scale,
                )
            })
            .on_release(Event::Drop)
            .on_exit(Event::Leave)
            .into()
    });
    container(area)
        .width(Length::Fill)
        .height(Length::Fixed(HEIGHT))
        .style(area_style)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(output: &str, x: f64, y: f64, width: f64, height: f64) -> Tile {
        Tile {
            output: output.into(),
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn snaps_beside_and_lines_up_edges() {
        let laptop = tile("eDP-1", 0.0, 0.0, 1920.0, 1200.0);
        let external = tile("DP-1", 3000.0, 400.0, 2560.0, 1440.0);
        // Dropped a little right of the laptop and 30 px low: it touches the
        // laptop's right edge, its top lined up with the laptop's.
        assert_eq!(snap(&external, 1990.0, 30.0, std::slice::from_ref(&laptop)), (1920, 0));
        // Dropped well below: it sits under the laptop.
        assert_eq!(
            snap(&external, 200.0, 1500.0, std::slice::from_ref(&laptop)),
            (200, 1200)
        );
        // Dropped far left: left of it, bottoms lined up when close.
        assert_eq!(snap(&external, -2700.0, -200.0, &[laptop]), (-2560, -240));
    }

    #[test]
    fn never_overlaps() {
        let a = tile("A", 0.0, 0.0, 1920.0, 1080.0);
        let b = tile("B", 1920.0, 0.0, 1920.0, 1080.0);
        let moving = tile("C", 0.0, 0.0, 1920.0, 1080.0);
        let (x, y) = snap(&moving, 1000.0, 100.0, &[a.clone(), b.clone()]);
        let landed = moving.at(x as f64, y as f64);
        assert!(!landed.overlaps(&a) && !landed.overlaps(&b));
    }

    #[test]
    fn stays_without_others() {
        let alone = tile("eDP-1", 0.0, 0.0, 1920.0, 1200.0);
        assert_eq!(snap(&alone, 12.4, -3.6, &[]), (12, -4));
    }

    #[test]
    fn a_drag_starts_past_a_few_pixels() {
        let mut d = Drag {
            output: "DP-1".into(),
            grab: (10.0, 10.0),
            at: (0.0, 0.0),
            moved: false,
        };
        d.follow((13.0, 14.0), (0.0, 0.0));
        assert!(!d.moved);
        d.follow((30.0, 10.0), (0.0, 0.0));
        assert!(d.moved);
        assert_eq!(d.at, (20.0, 0.0));
    }
}
