//! The layout, copied from hyprlock.conf: two columns over a blurred
//! wallpaper, weather and battery in the top corners, power buttons bottom
//! right. Positions are hyprlock's, through [`look::place`].

use iced::widget::{Space, container, image, mouse_area, row, stack, text, text_input};
use iced::{Background, Border, Color, ContentFit, Element, Font, Length, Padding};

use crate::app::{App, Message, PASSWORD_ID, PowerAction, outline};
use crate::look::{self, H, V, place};

fn faded(color: Color, alpha: f32) -> Color {
    Color {
        a: color.a * alpha,
        ..color
    }
}

/// Text with hyprlock's soft shadow: the same text in black, 2 px down-right.
fn label<'a>(content: impl Into<String>, points: f32, color: Color, font: Font, alpha: f32) -> Element<'a, Message> {
    let content = content.into();
    let size = look::pt(points);
    let shadow = container(
        text(content.clone())
            .size(size)
            .font(font)
            .color(faded(look::SHADOW, alpha)),
    )
    .padding(Padding::default().top(2.0).left(2.0));
    let face = container(text(content).size(size).font(font).color(faded(color, alpha)))
        .padding(Padding::default().bottom(2.0).right(2.0));
    stack![shadow, face].into()
}

/// Bold like hyprlock's `<b>`: only the Regular Iosevka face is installed
/// and iced does not synthesise bold, so the glyphs are drawn a few times,
/// 1 px apart, as Pango's synthetic bold does.
fn bold_label<'a>(content: impl Into<String>, points: f32, color: Color, alpha: f32) -> Element<'a, Message> {
    let content = content.into();
    let size = look::pt(points);
    let spread = (size / 40.0).round().max(1.0) as u16;
    let shadow = container(
        text(content.clone())
            .size(size)
            .font(look::FONT)
            .color(faded(look::SHADOW, alpha)),
    )
    .padding(Padding::default().top(2.0).left(2.0));
    let mut layers: Vec<Element<'a, Message>> = vec![shadow.into()];
    for step in 0..=spread {
        let face = text(content.clone())
            .size(size)
            .font(look::FONT)
            .color(faded(color, alpha));
        layers.push(
            container(face)
                .padding(
                    Padding::default()
                        .left(f32::from(step))
                        .right(f32::from(spread - step) + 2.0)
                        .bottom(2.0),
                )
                .into(),
        );
    }
    stack(layers).into()
}

/// Every output shows the same screen.
pub fn view_for(app: &App, _output: iced::window::Id) -> Element<'_, Message> {
    view(app)
}

pub fn view(app: &App) -> Element<'_, Message> {
    let a = app.opacity();
    let mut layers: Vec<Element<'_, Message>> = vec![background(app, a)];

    // left column
    layers.push(place(
        label(app.day.clone(), 18.0, app.accent(), look::FONT, a),
        H::Left,
        V::Center,
        look::COL_X,
        165.0,
    ));
    layers.push(place(
        bold_label(app.clock.clone(), 150.0, look::FG, a),
        H::Left,
        V::Center,
        look::COL_X,
        50.0,
    ));
    if let Some(art) = app.art() {
        layers.push(place(
            image(art.clone())
                .width(64)
                .height(64)
                .content_fit(ContentFit::Cover)
                .border_radius(12)
                .opacity(a),
            H::Left,
            V::Center,
            look::COL_X,
            -110.0,
        ));
        layers.push(place(
            label(app.title.clone(), 15.0, look::FG, look::FONT, a),
            H::Left,
            V::Center,
            224.0,
            -97.0,
        ));
        layers.push(place(
            label(app.artist.clone(), 13.0, look::MUTED, look::FONT, a),
            H::Left,
            V::Center,
            224.0,
            -123.0,
        ));
    }

    // right column
    layers.push(place(avatar(app, a), H::Right, V::Center, look::COL_X, 115.0));
    layers.push(place(
        bold_label(app.user().to_string(), 22.0, look::FG, a),
        H::Right,
        V::Center,
        look::COL_X,
        20.0,
    ));
    layers.push(place(
        password_field(app, a),
        H::Right,
        V::Center,
        look::COL_X + app.shake(),
        -50.0,
    ));
    layers.push(place(
        label(app.fp_prompt.clone(), 13.0, look::MUTED, look::FONT, a),
        H::Right,
        V::Center,
        look::COL_X,
        -102.0,
    ));

    // corners
    if let Some(weather) = &app.weather {
        let glyph = label(weather.glyph.clone(), 14.0, weather.glyph_color, look::FONT, a);
        let rest = label(weather.text.clone(), 14.0, look::MUTED, look::FONT, a);
        layers.push(place(
            row![glyph, rest],
            H::Left,
            V::Top,
            look::CORNER_X,
            look::CORNER_TOP,
        ));
    }
    layers.push(place(
        label(app.battery.clone(), 14.0, look::MUTED, look::FONT, a),
        H::Right,
        V::Top,
        look::CORNER_X,
        look::CORNER_TOP,
    ));
    for (index, (glyph, color, action)) in [
        ("󰐥", Color { a: 0.85, ..look::RED }, PowerAction::PowerOff),
        ("󰜉", look::MUTED, PowerAction::Reboot),
        ("󰒲", look::MUTED, PowerAction::Hibernate),
        ("󰤄", look::MUTED, PowerAction::Suspend),
    ]
    .into_iter()
    .enumerate()
    {
        let button = mouse_area(
            container(text(glyph).size(look::pt(20.0)).font(look::FONT).color(faded(color, a))).padding([4, 8]),
        )
        .on_press(Message::Power(action))
        .interaction(iced::mouse::Interaction::Pointer);
        let x = look::CORNER_X + look::POWER_STEP * index as f32;
        layers.push(place(button, H::Right, V::Bottom, x, look::POWER_BOTTOM));
    }

    stack(layers).width(Length::Fill).height(Length::Fill).into()
}

fn background(app: &App, a: f32) -> Element<'_, Message> {
    match &app.background {
        Some(handle) => image(handle.clone())
            .width(Length::Fill)
            .height(Length::Fill)
            .content_fit(ContentFit::Cover)
            .opacity(a)
            .into(),
        None => container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(faded(look::BACKDROP, a))),
                ..container::Style::default()
            })
            .into(),
    }
}

/// 120 px circle with a 3 px accent ring.
fn avatar(app: &App, a: f32) -> Element<'_, Message> {
    container(
        image(app.avatar.clone())
            .width(120)
            .height(120)
            .content_fit(ContentFit::Cover)
            .border_radius(60)
            .opacity(a),
    )
    .padding(3)
    .style(move |_| container::Style {
        border: Border {
            color: faded(app.accent(), a),
            width: 3.0,
            radius: 63.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

fn password_field(app: &App, a: f32) -> Element<'_, Message> {
    let failing = app.fail_text();
    let placeholder = failing.clone().unwrap_or_else(|| "Password".into());
    let font = if failing.is_some() && app.password.is_empty() {
        Font {
            style: iced::font::Style::Italic,
            ..look::FONT
        }
    } else {
        look::FONT
    };
    let border = faded(outline(app), a);
    let placeholder_color = if failing.is_some() { look::FG } else { look::MUTED };
    text_input(&placeholder, &app.password)
        .id(PASSWORD_ID)
        .secure(true)
        .on_input(Message::Input)
        .on_submit(Message::Submit)
        .font(font)
        .size(18)
        .padding([17, 16])
        .width(340)
        .align_x(iced::alignment::Horizontal::Center)
        .style(move |_, _| text_input::Style {
            background: Background::Color(faded(look::FIELD_FILL, a)),
            border: Border {
                color: border,
                width: 2.0,
                radius: 12.0.into(),
            },
            icon: faded(look::MUTED, a),
            placeholder: faded(placeholder_color, a),
            value: faded(look::FG, a),
            selection: faded(app.accent(), a),
        })
        .into()
}
