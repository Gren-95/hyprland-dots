//! Colours, fonts and widget styles, the same as the settings app's (apps/settings/src/style.rs, taken from
//! config/quickshell/Theme.qml) so the editor looks like the rest of the dots.

use std::path::Path;

use iced::widget::{button, container};
use iced::{Background, Border, Color, Theme, border};

pub const BG: Color = rgb(0x1c1917);
pub const BG_DEEP: Color = rgb(0x16130f);
pub const BG_HOVER: Color = rgb(0x231f1d);
pub const BG_ACTIVE: Color = rgb(0x332e2b);
pub const BORDER: Color = rgb(0x3a3633);
pub const BORDER_SUBTLE: Color = rgb(0x2a2624);
pub const FG: Color = rgb(0xfafaf9);
pub const FG_MUTED: Color = rgb(0xd6d3d1);
pub const MUTED_DEEP: Color = rgb(0x78716c);
pub const RED: Color = rgb(0xff4d5e);
pub const GREEN: Color = rgb(0x2ee59d);
pub const YELLOW: Color = rgb(0xffc531);
const ORANGE: Color = rgb(0xff7a1a);

/// Text font: GNOME's interface font (adwaita-sans-fonts), as in the settings app.
pub const FONT: iced::Font = iced::Font::with_name("Adwaita Sans");
pub const FONT_BOLD: iced::Font = iced::Font {
    weight: iced::font::Weight::Bold,
    ..FONT
};

const fn rgb(hex: u32) -> Color {
    Color::from_rgb(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    )
}

fn parse_hex(hex: &str) -> Option<Color> {
    let digits = hex.trim().strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(rgb)
}

/// The shell's accent colour by `accent-primary` name, as the settings app reads it.
pub fn accent(name: &str, auto_hex: &str) -> Color {
    match name {
        "blue" => rgb(0x4c9aff),
        "green" => GREEN,
        "red" => RED,
        "yellow" => YELLOW,
        "purple" => rgb(0xb57bff),
        "pink" => rgb(0xff6fb5),
        "teal" => rgb(0x2ee6d6),
        "slate" => rgb(0x94a3b8),
        "auto" => parse_hex(auto_hex).unwrap_or(ORANGE),
        _ => ORANGE,
    }
}

/// The accent from the shell's settings store.
pub fn accent_from(store: &Path) -> Color {
    let read = |file: &str| std::fs::read_to_string(store.join(file)).unwrap_or_default();
    accent(read("accent-primary").trim(), &read("accent-auto-hex"))
}

pub fn theme(accent: Color) -> Theme {
    Theme::custom(
        "Dots",
        iced::theme::Palette {
            background: BG,
            text: FG,
            primary: accent,
            success: GREEN,
            warning: YELLOW,
            danger: RED,
        },
    )
}

/// The toolbar along the top.
pub fn toolbar(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: border::radius(0.0),
        },
        text_color: Some(FG),
        ..container::Style::default()
    }
}

/// Behind the picture.
pub fn board(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_DEEP)),
        ..container::Style::default()
    }
}

/// A toolbar button; `on` ones (the tool in use) are filled with the accent.
pub fn tool(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let accent = theme.palette().primary;
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (background, text_color) = match (on, status) {
            (_, button::Status::Disabled) => (BG_HOVER, MUTED_DEEP),
            (true, _) => (
                if hovered { Color { a: 0.85, ..accent } } else { accent },
                rgb(0x0c0a09),
            ),
            (false, _) => (if hovered { BG_ACTIVE } else { BG_HOVER }, FG_MUTED),
        };
        button::Style {
            background: Some(Background::Color(background)),
            text_color,
            border: Border {
                color: BORDER_SUBTLE,
                width: 1.0,
                radius: border::radius(7.0),
            },
            ..button::Style::default()
        }
    }
}

/// A colour swatch; the chosen one has a ring.
pub fn swatch(color: Color, chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color: if chosen {
                    FG
                } else if hovered {
                    FG_MUTED
                } else {
                    BORDER
                },
                width: if chosen { 2.5 } else { 1.0 },
                radius: border::radius(11.0),
            },
            ..button::Style::default()
        }
    }
}

/// A tooltip under a toolbar button.
pub fn tip(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_ACTIVE)),
        border: Border {
            color: BORDER,
            width: 1.0,
            radius: border::radius(6.0),
        },
        text_color: Some(FG),
        ..container::Style::default()
    }
}
