//! The editor window: a toolbar over the picture. Shapes are drawn by dragging on the picture; the picture shown is
//! the one render.rs makes, so what is shown is what is saved.

use std::path::PathBuf;

use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, LineJoin, Path, Stroke};
use iced::widget::{Space, button, canvas::Canvas, column, container, image, row, stack, text, text_input, tooltip};
use iced::{Alignment, ContentFit, Element, Length, Rectangle, Renderer, Size, Subscription, Task, Theme};

use lucide_iced::bytes as ico;

use crate::fit::Fit;
use crate::output;
use crate::render::{self, Fonts, Picture};
use crate::shapes::{self, Area, Color, Drawing, PALETTE, Point, Shape};
use crate::style;

const TEXT_INPUT: &str = "annotation-text";
const BAR_PADDING: u16 = 8;
const SWATCH: f32 = 22.0;
/// Symbol size in the toolbar.
const ICON: f32 = 16.0;

/// A lucide symbol's SVG.
type Icon = &'static [u8];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Arrow,
    Box,
    Pen,
    Text,
    Blur,
    Crop,
}

/// Each tool's label and key.
const TOOLS: [(Tool, &str, &str, Icon); 6] = [
    (Tool::Arrow, "Arrow", "a", ico::MOVE_UP_RIGHT),
    (Tool::Box, "Box", "r", ico::SQUARE),
    (Tool::Pen, "Pen", "p", ico::PEN_LINE),
    (Tool::Text, "Text", "t", ico::TYPE),
    (Tool::Blur, "Blur", "b", ico::DROPLET),
    (Tool::Crop, "Crop", "c", ico::CROP),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thickness {
    Thin,
    Medium,
    Thick,
}

/// Each thickness: its name and the size of the dot that shows it.
const THICKNESSES: [(Thickness, &str, f32); 3] = [
    (Thickness::Thin, "Thin", 8.0),
    (Thickness::Medium, "Medium", 12.0),
    (Thickness::Thick, "Thick", 16.0),
];

impl Thickness {
    /// Line width in picture pixels.
    fn line(self) -> f32 {
        match self {
            Thickness::Thin => 4.0,
            Thickness::Medium => 7.0,
            Thickness::Thick => 12.0,
        }
    }

    /// Text size in picture pixels.
    fn text(self) -> f32 {
        match self {
            Thickness::Thin => 24.0,
            Thickness::Medium => 36.0,
            Thickness::Thick => 56.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Tool(Tool),
    Color(Color),
    Thickness(Thickness),
    /// A click with the text tool, in picture pixels.
    Press(Point),
    /// A finished drag with any other tool: where it went, in picture pixels.
    Stroke(Vec<Point>),
    Typed(String),
    Commit,
    Undo,
    Redo,
    Copy,
    Save,
    Key(keyboard::Event),
    /// The window's new width, for how much the toolbar shows.
    Resized(f32),
}

/// How much the toolbar shows at a window width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    /// Tools with symbol, name and key.
    Full,
    /// Tools as symbols, their names in tooltips.
    Icons,
    /// Copy and Save as symbols too.
    Narrow,
}

impl Density {
    const FULL_FROM: f32 = 1100.0;
    const ICONS_FROM: f32 = 700.0;

    pub fn for_width(width: f32) -> Self {
        if width >= Self::FULL_FROM {
            Density::Full
        } else if width >= Self::ICONS_FROM {
            Density::Icons
        } else {
            Density::Narrow
        }
    }
}

/// The tooltips of the tools when they show only their symbol, in Tool order.
const TOOL_HINTS: [&str; 6] = ["Arrow (A)", "Box (R)", "Pen (P)", "Text (T)", "Blur (B)", "Crop (C)"];

/// A line under the toolbar: what the last copy or save did.
#[derive(Debug, Clone, PartialEq)]
enum Status {
    Done(String),
    Failed(String),
}

pub struct App {
    original: PathBuf,
    base: Picture,
    drawing: Drawing,
    fonts: Fonts,
    preview: image::Handle,
    accent: iced::Color,
    /// The window's width, for the toolbar.
    width: f32,
    tool: Tool,
    color: Color,
    thickness: Thickness,
    /// Text being typed and where it goes.
    typing: Option<(Point, String)>,
    status: Option<Status>,
}

fn ui_color(color: Color) -> iced::Color {
    iced::Color::from_rgb8(color.r, color.g, color.b)
}

impl App {
    /// `width` is the window's width when it opens.
    pub fn new(original: PathBuf, base: Picture, accent: iced::Color, width: f32) -> Self {
        let mut app = Self {
            original,
            preview: image::Handle::from_rgba(base.width(), base.height(), base.rgba()),
            base,
            drawing: Drawing::default(),
            fonts: Fonts::new(),
            accent,
            width,
            tool: Tool::Arrow,
            color: shapes::RED,
            thickness: Thickness::Medium,
            typing: None,
            status: None,
        };
        app.refresh();
        app
    }

    pub fn title(&self) -> String {
        let name = self
            .original
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        format!("Edit screenshot — {}", name.unwrap_or_default())
    }

    pub fn theme(&self) -> Theme {
        style::theme(self.accent)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            keyboard::listen().map(Message::Key),
            iced::window::resize_events().map(|(_, size)| Message::Resized(size.width)),
        ])
    }

    /// The picture as shown: the drawing without the crop, which is shown as a frame.
    fn refresh(&mut self) {
        let shown = render::render(&self.base, &self.drawing, &mut self.fonts, false);
        self.preview = image::Handle::from_rgba(shown.width(), shown.height(), shown.rgba());
    }

    fn picture_size(&self) -> Size {
        Size::new(self.base.width() as f32, self.base.height() as f32)
    }

    fn commit_text(&mut self) {
        if let Some((at, content)) = self.typing.take() {
            let shape = Shape::Text {
                at,
                text: content,
                color: self.color,
                size: self.thickness.text(),
            };
            if shape.is_visible() {
                self.drawing.push(shape);
                self.refresh();
            }
        }
    }

    /// A click with the text tool: text goes there.
    fn press(&mut self, at: Point) -> Task<Message> {
        self.status = None;
        if self.tool != Tool::Text {
            return Task::none();
        }
        self.commit_text();
        self.typing = Some((at, String::new()));
        iced::widget::operation::focus(TEXT_INPUT)
    }

    fn stroke(&mut self, points: &[Point]) {
        self.status = None;
        match dragged(self.tool, points, self.color, self.thickness) {
            Some(Dragged::Shape(shape)) if shape.is_visible() => {
                self.drawing.push(shape);
                self.refresh();
            }
            Some(Dragged::Crop(crop)) => {
                let keep = Shape::Blur { area: crop }.is_visible();
                // A click without a drag takes the crop away.
                if keep || self.drawing.crop().is_some() {
                    self.drawing.set_crop(keep.then_some(crop));
                }
            }
            Some(Dragged::Shape(_)) | None => {}
        }
    }

    /// The finished picture, cropped, as PNG.
    fn export(&mut self) -> Result<Vec<u8>, String> {
        self.commit_text();
        render::render(&self.base, &self.drawing, &mut self.fonts, true).png()
    }

    fn report(&mut self, result: Result<String, String>) {
        self.status = Some(match result {
            Ok(done) => Status::Done(done),
            Err(error) => Status::Failed(error),
        });
    }

    fn key(&mut self, event: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return Task::none();
        };
        if key == Key::Named(Named::Escape) {
            return self.escape();
        }
        if modifiers.command() {
            return match key.as_ref() {
                Key::Character("z") if modifiers.shift() => self.update(Message::Redo),
                Key::Character("z") => self.update(Message::Undo),
                Key::Character("y") => self.update(Message::Redo),
                Key::Character("c") => self.update(Message::Copy),
                Key::Character("s") => self.update(Message::Save),
                _ => Task::none(),
            };
        }
        if self.typing.is_some() || modifiers != Modifiers::empty() {
            return Task::none();
        }
        let tool = TOOLS
            .iter()
            .find(|(_, _, letter, _)| key.as_ref() == Key::Character(letter));
        match tool {
            Some((tool, ..)) => self.update(Message::Tool(*tool)),
            None => Task::none(),
        }
    }

    /// Esc drops the text being typed, else closes the editor.
    fn escape(&mut self) -> Task<Message> {
        if self.typing.take().is_some() {
            return Task::none();
        }
        iced::exit()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tool(tool) => {
                self.commit_text();
                self.tool = tool;
            }
            Message::Color(color) => self.color = color,
            Message::Thickness(thickness) => self.thickness = thickness,
            Message::Press(at) => return self.press(at),
            Message::Stroke(points) => self.stroke(&points),
            Message::Typed(content) => {
                if let Some((_, typed)) = &mut self.typing {
                    *typed = content;
                }
            }
            Message::Commit => self.commit_text(),
            Message::Undo => {
                self.commit_text();
                if self.drawing.undo() {
                    self.refresh();
                }
            }
            Message::Redo => {
                if self.drawing.redo() {
                    self.refresh();
                }
            }
            Message::Copy => {
                let result = self.export().and_then(|png| output::copy(&png));
                self.report(result.map(|()| "Copied to the clipboard".to_owned()));
            }
            Message::Save => {
                let result = self.export().and_then(|png| output::save(&png, &self.original));
                self.report(result.map(|path| format!("Saved to {}", path.display())));
            }
            Message::Key(event) => return self.key(event),
            Message::Resized(width) => self.width = width,
        }
        Task::none()
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let density = Density::for_width(self.width);
        let tools = TOOLS.iter().map(|&(tool, label, letter, symbol)| {
            let content: Element<'_, Message> = match density {
                Density::Full => row![
                    icon(symbol, ICON),
                    text(label),
                    text(letter.to_uppercase()).size(11).color(style::MUTED_DEEP)
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                Density::Icons | Density::Narrow => icon(symbol, ICON),
            };
            let button = button(content)
                .padding(if density == Density::Full { [5, 10] } else { [6, 9] })
                .style(style::tool(self.tool == tool))
                .on_press(Message::Tool(tool));
            match density {
                Density::Full => button.into(),
                Density::Icons | Density::Narrow => hint(button, TOOL_HINTS[tool as usize]),
            }
        });
        let swatches = PALETTE.iter().map(|&color| {
            button(Space::new().width(SWATCH).height(SWATCH))
                .padding(0)
                .width(SWATCH)
                .height(SWATCH)
                .style(style::swatch(ui_color(color), self.color == color))
                .on_press(Message::Color(color))
                .into()
        });
        let sizes = THICKNESSES.iter().map(|&(thickness, name, dot)| {
            let symbol = container(icon(ico::CIRCLE, dot)).center(ICON);
            let size = button(symbol)
                .padding([5, 8])
                .style(style::tool(self.thickness == thickness))
                .on_press(Message::Thickness(thickness));
            hint(size, name)
        });
        let labelled = density != Density::Narrow;
        let history = row![
            hint(icon_button(ico::UNDO_2, None, false, Message::Undo), "Undo (Ctrl+Z)"),
            hint(
                icon_button(ico::REDO_2, None, false, Message::Redo),
                "Redo (Ctrl+Shift+Z)"
            ),
        ]
        .spacing(4);
        let finish = row![
            hint(
                icon_button(ico::COPY, labelled.then_some("Copy"), false, Message::Copy),
                "Copy to the clipboard (Ctrl+C)"
            ),
            hint(
                icon_button(ico::SAVE, labelled.then_some("Save"), true, Message::Save),
                "Save to the screenshot folder (Ctrl+S)"
            ),
        ]
        .spacing(4);
        // Each tool, the swatches and the sizes wrap onto more lines when the window is too narrow for them; undo,
        // redo, copy and save stay at the right.
        let groups = [
            row(swatches).spacing(6).align_y(Alignment::Center).height(30).into(),
            row(sizes).spacing(4).into(),
        ];
        let drawing = row(tools.chain(groups))
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6);
        // Top-aligned: when the tools wrap onto more lines, undo, redo, copy and save stay on the first one.
        let bar = row![container(drawing).width(Length::Fill), history, finish]
            .spacing(14)
            .align_y(Alignment::Start);
        container(bar)
            .padding(BAR_PADDING)
            .width(Length::Fill)
            .style(style::toolbar)
            .into()
    }

    /// Under the toolbar: the text being typed, or what the last copy or save did.
    fn line(&self) -> Option<Element<'_, Message>> {
        if let Some((_, typed)) = &self.typing {
            let input = text_input("Type, then Enter", typed)
                .id(TEXT_INPUT)
                .on_input(Message::Typed)
                .on_submit(Message::Commit)
                .padding([5, 10])
                .width(Length::Fixed(360.0));
            return Some(container(input).padding([0, BAR_PADDING]).into());
        }
        let (message, color) = match self.status.as_ref()? {
            Status::Done(done) => (done.as_str(), style::GREEN),
            Status::Failed(error) => (error.as_str(), style::RED),
        };
        Some(
            container(text(message).color(color))
                .padding([0, BAR_PADDING + 4])
                .into(),
        )
    }

    pub fn view(&self) -> Element<'_, Message> {
        // The picture is its own widget under the canvas: inside one canvas iced draws lines before pictures, so the
        // shape being dragged out would be hidden under the picture. Both fit the picture the same way (Fit).
        let picture = image(self.preview.clone())
            .content_fit(ContentFit::Contain)
            .width(Length::Fill)
            .height(Length::Fill);
        let board = container(stack![
            picture,
            Canvas::new(Board(self)).width(Length::Fill).height(Length::Fill),
        ])
        .padding(12)
        .style(style::board);
        let mut page = column![self.toolbar()];
        if let Some(line) = self.line() {
            page = page.push(
                container(line)
                    .padding([6, 0])
                    .width(Length::Fill)
                    .style(style::toolbar),
            );
        }
        page.push(board).into()
    }
}

/// A lucide symbol that takes the colour of the text around it, as in the settings app.
fn icon<'a>(symbol: Icon, size: f32) -> Element<'a, Message> {
    lucide_iced::themed_icon(symbol, size)
}

/// A button with a symbol and, when given, a label.
fn icon_button<'a>(symbol: Icon, label: Option<&'a str>, primary: bool, message: Message) -> Element<'a, Message> {
    let content = match label {
        Some(label) => row![icon(symbol, ICON), text(label)]
            .spacing(6)
            .align_y(Alignment::Center)
            .into(),
        None => icon(symbol, ICON),
    };
    button(content)
        .padding([6, 10])
        .style(style::tool(primary))
        .on_press(message)
        .into()
}

/// `content` with `text` shown under it on hover.
fn hint<'a>(content: impl Into<Element<'a, Message>>, label: &'a str) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(label).size(12)).padding([4, 8]).style(style::tip),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .into()
}

/// What a drag makes.
#[derive(Debug, Clone, PartialEq)]
enum Dragged {
    Shape(Shape),
    Crop(Area),
}

/// What a drag with `tool` through `points` (the first is where it started) makes; nothing for the text tool.
fn dragged(tool: Tool, points: &[Point], color: Color, thickness: Thickness) -> Option<Dragged> {
    let (&first, &last) = (points.first()?, points.last()?);
    let (area, width) = (Area::between(first, last), thickness.line());
    let shape = match tool {
        Tool::Arrow => Shape::Arrow {
            from: first,
            to: last,
            color,
            width,
        },
        Tool::Box => Shape::Box { area, color, width },
        Tool::Pen => Shape::Pen {
            points: points.to_vec(),
            color,
            width,
        },
        Tool::Blur => Shape::Blur { area },
        Tool::Crop => return Some(Dragged::Crop(area)),
        Tool::Text => return None,
    };
    Some(Dragged::Shape(shape))
}

/// Over the picture: the drag in progress, the text being typed and the crop frame.
struct Board<'a>(&'a App);

fn stroke(color: iced::Color, width: f32) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width(width)
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round)
}

fn draw_draft(frame: &mut Frame, shape: &Shape, fit: Fit) {
    let scale = fit.scale;
    match shape {
        Shape::Arrow { from, to, color, width } => {
            let (left, right) = shapes::arrow_head(*from, *to, render::head_size(*width));
            let back = Point {
                x: (left.x + right.x) / 2.0,
                y: (left.y + right.y) / 2.0,
            };
            let shaft = Path::line(fit.to_screen(*from), fit.to_screen(back));
            frame.stroke(&shaft, stroke(ui_color(*color), width * scale));
            let head = Path::new(|path| {
                path.move_to(fit.to_screen(*to));
                path.line_to(fit.to_screen(left));
                path.line_to(fit.to_screen(right));
                path.close();
            });
            frame.fill(&head, ui_color(*color));
        }
        Shape::Box { area, color, width } => {
            let rect = fit.area(*area);
            frame.stroke(
                &Path::rectangle(rect.position(), rect.size()),
                stroke(ui_color(*color), width * scale),
            );
        }
        Shape::Pen { points, color, width } => {
            let line = Path::new(|path| {
                for (i, point) in points.iter().enumerate() {
                    if i == 0 {
                        path.move_to(fit.to_screen(*point));
                    } else {
                        path.line_to(fit.to_screen(*point));
                    }
                }
            });
            frame.stroke(&line, stroke(ui_color(*color), width * scale));
        }
        Shape::Blur { area } => {
            let rect = fit.area(*area);
            let path = Path::rectangle(rect.position(), rect.size());
            frame.fill(
                &path,
                iced::Color {
                    a: 0.18,
                    ..iced::Color::WHITE
                },
            );
            frame.stroke(&path, stroke(iced::Color::WHITE, 1.5));
        }
        Shape::Text { .. } => {}
    }
}

/// Darkens what the crop leaves out and frames what it keeps.
fn draw_crop(frame: &mut Frame, shown: Rectangle, keep: Rectangle, accent: iced::Color) {
    let shade = iced::Color {
        a: 0.6,
        ..iced::Color::BLACK
    };
    let (right, bottom) = (keep.x + keep.width, keep.y + keep.height);
    let parts = [
        Rectangle {
            x: shown.x,
            y: shown.y,
            width: shown.width,
            height: keep.y - shown.y,
        },
        Rectangle {
            x: shown.x,
            y: bottom,
            width: shown.width,
            height: shown.y + shown.height - bottom,
        },
        Rectangle {
            x: shown.x,
            y: keep.y,
            width: keep.x - shown.x,
            height: keep.height,
        },
        Rectangle {
            x: right,
            y: keep.y,
            width: shown.x + shown.width - right,
            height: keep.height,
        },
    ];
    for part in parts.into_iter().filter(|part| part.width > 0.0 && part.height > 0.0) {
        frame.fill_rectangle(part.position(), part.size(), shade);
    }
    frame.stroke(
        &Path::rectangle(keep.position(), keep.size()),
        Stroke::default().with_color(accent).with_width(2.0),
    );
}

impl canvas::Program<Message> for Board<'_> {
    /// The drag in progress, in picture pixels: where it started and where the pointer is (every point for the pen).
    /// It lives here, not in the app, so that each move only redraws the canvas.
    type State = Option<Vec<Point>>;

    fn update(
        &self,
        drag: &mut Option<Vec<Point>>,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let fit = Fit::new(self.0.picture_size(), bounds.size());
        let canvas::Event::Mouse(event) = event else {
            return None;
        };
        match event {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let at = fit.to_picture(cursor.position_in(bounds)?);
                if self.0.tool == Tool::Text {
                    return Some(canvas::Action::publish(Message::Press(at)).and_capture());
                }
                *drag = Some(vec![at]);
                Some(canvas::Action::request_redraw().and_capture())
            }
            mouse::Event::CursorMoved { .. } => {
                let points = drag.as_mut()?;
                let at = fit.to_picture(cursor.position_from(bounds.position())?);
                if self.0.tool != Tool::Pen {
                    points.truncate(1);
                }
                points.push(at);
                Some(canvas::Action::request_redraw().and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let points = drag.take()?;
                Some(canvas::Action::publish(Message::Stroke(points)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        drag: &Option<Vec<Point>>,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry<Renderer>> {
        let app = self.0;
        let fit = Fit::new(app.picture_size(), bounds.size());
        let shown = fit.area(Area {
            x: 0.0,
            y: 0.0,
            width: app.picture_size().width,
            height: app.picture_size().height,
        });
        let mut frame = Frame::new(renderer, bounds.size());
        let dragged = drag
            .as_deref()
            .and_then(|points| dragged(app.tool, points, app.color, app.thickness));
        if let Some(Dragged::Shape(shape)) = &dragged {
            draw_draft(&mut frame, shape, fit);
        }
        if let Some((at, typed)) = &app.typing {
            let caret = format!("{typed}|");
            frame.fill_text(canvas::Text {
                content: caret,
                position: fit.to_screen(*at),
                color: ui_color(app.color),
                size: (app.thickness.text() * fit.scale).into(),
                font: style::FONT_BOLD,
                ..canvas::Text::default()
            });
        }
        let dragged_crop = match dragged {
            Some(Dragged::Crop(crop)) => Some(crop),
            _ => None,
        };
        if let Some(crop) = dragged_crop.or(app.drawing.crop()) {
            draw_crop(
                &mut frame,
                shown,
                fit.area(crop.clamped(app.base.width(), app.base.height())),
                theme.palette().primary,
            );
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &Option<Vec<Point>>,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        match (cursor.is_over(bounds), self.0.tool) {
            (false, _) => mouse::Interaction::default(),
            (true, Tool::Text) => mouse::Interaction::Text,
            (true, _) => mouse::Interaction::Crosshair,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new(
            PathBuf::from("/x/shot.png"),
            Picture::filled(200, 100, [128, 128, 128, 255]),
            style::GREEN,
            1200.0,
        )
    }

    fn drag(app: &mut App, from: (f32, f32), to: (f32, f32)) {
        let points = vec![Point { x: from.0, y: from.1 }, Point { x: to.0, y: to.1 }];
        let _ = app.update(Message::Stroke(points));
    }

    #[test]
    fn the_toolbar_gets_smaller_with_the_window() {
        assert_eq!(Density::for_width(1400.0), Density::Full);
        assert_eq!(Density::for_width(1100.0), Density::Full);
        assert_eq!(Density::for_width(900.0), Density::Icons);
        assert_eq!(Density::for_width(500.0), Density::Narrow);
    }

    #[test]
    fn tool_hints_follow_the_tool_order() {
        for (tool, label, letter, _) in TOOLS {
            assert_eq!(
                TOOL_HINTS[tool as usize],
                format!("{label} ({})", letter.to_uppercase())
            );
        }
    }

    #[test]
    fn a_drag_adds_a_shape_of_the_tool() {
        let mut app = app();
        let _ = app.update(Message::Tool(Tool::Box));
        drag(&mut app, (10.0, 10.0), (60.0, 40.0));
        assert!(matches!(app.drawing.shapes()[..], [Shape::Box { .. }]));
    }

    #[test]
    fn a_click_without_a_drag_adds_nothing() {
        let mut app = app();
        drag(&mut app, (10.0, 10.0), (10.0, 10.0));
        assert!(app.drawing.shapes().is_empty());
    }

    #[test]
    fn crop_by_drag_and_a_click_takes_it_away() {
        let mut app = app();
        let _ = app.update(Message::Tool(Tool::Crop));
        drag(&mut app, (10.0, 10.0), (60.0, 40.0));
        assert!(app.drawing.crop().is_some());
        drag(&mut app, (5.0, 5.0), (5.0, 5.0));
        assert!(app.drawing.crop().is_none());
    }

    #[test]
    fn typed_text_is_kept_on_enter() {
        let mut app = app();
        let _ = app.update(Message::Tool(Tool::Text));
        let _ = app.update(Message::Press(Point { x: 5.0, y: 5.0 }));
        let _ = app.update(Message::Typed("Look".into()));
        let _ = app.update(Message::Commit);
        assert!(matches!(&app.drawing.shapes()[..], [Shape::Text { text, .. }] if text == "Look"));
        assert!(app.typing.is_none());
    }

    #[test]
    fn switching_tools_keeps_the_text_being_typed() {
        let mut app = app();
        let _ = app.update(Message::Tool(Tool::Text));
        let _ = app.update(Message::Press(Point { x: 5.0, y: 5.0 }));
        let _ = app.update(Message::Typed("Here".into()));
        let _ = app.update(Message::Tool(Tool::Arrow));
        assert_eq!(app.drawing.shapes().len(), 1);
    }

    #[test]
    fn escape_drops_the_text_being_typed() {
        let mut app = app();
        let _ = app.update(Message::Tool(Tool::Text));
        let _ = app.update(Message::Press(Point { x: 5.0, y: 5.0 }));
        let _ = app.update(Message::Typed("nope".into()));
        let _ = app.escape();
        assert!(app.typing.is_none());
        assert!(app.drawing.shapes().is_empty());
    }
}
