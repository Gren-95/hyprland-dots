//! Colours, fonts and placement, copied from the hyprlock.conf this lock
//! screen replaces (see docs/superpowers/specs/2026-12-07-lockscreen-design.md).

use iced::widget::container;
use iced::{Color, Element, Font, Length, Padding, alignment};

pub const FONT: Font = Font::with_name("Iosevka Nerd Font");

pub const FG: Color = Color::from_rgb8(0xfa, 0xfa, 0xf9);
pub const MUTED: Color = Color::from_rgb8(0xa8, 0xa2, 0x9e);
pub const ACCENT: Color = Color::from_rgb8(0xff, 0x7a, 0x1a);
pub const RED: Color = Color::from_rgb8(0xff, 0x4d, 0x5e);
pub const YELLOW: Color = Color::from_rgb8(0xff, 0xc5, 0x31);
pub const FIELD_BORDER: Color = Color::from_rgba8(120, 113, 108, 0.9);
pub const FIELD_FILL: Color = Color::from_rgba8(28, 25, 23, 0.85);
/// Drawn under labels, offset down-right, like hyprlock's text shadow.
pub const SHADOW: Color = Color::from_rgba8(0, 0, 0, 0.45);
/// Shown while the blurred background is missing.
pub const BACKDROP: Color = Color::from_rgb8(0x1c, 0x19, 0x17);

/// hyprlock font sizes are points; iced sizes are pixels (96 dpi).
pub fn pt(points: f32) -> f32 {
    points * 4.0 / 3.0
}

/// Left edge of the left column and right edge of the right column.
pub const COL_X: f32 = 140.0;
/// Weather and battery: distance from the side and from the top.
pub const CORNER_X: f32 = 56.0;
pub const CORNER_TOP: f32 = 40.0;
/// Power buttons: distance from the bottom, and from one to the next.
pub const POWER_BOTTOM: f32 = 48.0;
pub const POWER_STEP: f32 = 70.0;

#[derive(Debug, Clone, Copy)]
pub enum H {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum V {
    Top,
    Center,
    Bottom,
}

/// Top and bottom padding that put an element where hyprlock would: for
/// `Center`, `y` moves its centre up (positive) or down (negative) from the
/// screen centre; for `Top`/`Bottom`, `y` is the distance from that edge.
pub fn padding_for(v: V, y: f32) -> (f32, f32) {
    match v {
        V::Top => (y, 0.0),
        V::Bottom => (0.0, y),
        V::Center if y >= 0.0 => (0.0, 2.0 * y),
        V::Center => (-2.0 * y, 0.0),
    }
}

/// Places `content` on a full-screen layer: `x` from the chosen side, `y` as
/// in [`padding_for`].
pub fn place<'a, M: 'a>(content: impl Into<Element<'a, M>>, h: H, v: V, x: f32, y: f32) -> Element<'a, M> {
    let (top, bottom) = padding_for(v, y);
    let (left, right) = match h {
        H::Left => (x, 0.0),
        H::Right => (0.0, x),
    };
    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(match h {
            H::Left => alignment::Horizontal::Left,
            H::Right => alignment::Horizontal::Right,
        })
        .align_y(match v {
            V::Top => alignment::Vertical::Top,
            V::Center => alignment::Vertical::Center,
            V::Bottom => alignment::Vertical::Bottom,
        })
        .padding(Padding {
            top,
            right,
            bottom,
            left,
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_to_pixels() {
        assert_eq!(pt(150.0), 200.0);
        assert_eq!(pt(18.0), 24.0);
    }

    #[test]
    fn center_shift_up_pads_bottom() {
        assert_eq!(padding_for(V::Center, 50.0), (0.0, 100.0));
    }

    #[test]
    fn center_shift_down_pads_top() {
        assert_eq!(padding_for(V::Center, -110.0), (220.0, 0.0));
    }

    #[test]
    fn top_uses_distance() {
        assert_eq!(padding_for(V::Top, 40.0), (40.0, 0.0));
    }

    #[test]
    fn bottom_uses_distance() {
        assert_eq!(padding_for(V::Bottom, 48.0), (0.0, 48.0));
    }
}
