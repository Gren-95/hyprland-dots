//! dots-annotate: the dots' screenshot editor. Opens a picture for arrows, boxes, pen, text, blur and crop, then copies
//! it to the clipboard or saves it beside the other screenshots.

mod app;
mod fit;
mod output;
mod render;
mod shapes;
mod style;

use std::path::PathBuf;
use std::process::ExitCode;

use app::App;
use render::Picture;

/// Largest window the picture opens in, before the toolbar; it is fitted inside, keeping its shape.
const MAX_WINDOW: (f32, f32) = (1400.0, 860.0);
const MIN_WINDOW: (f32, f32) = (900.0, 400.0);
/// Toolbar, padding around the picture, and room for the text line.
const CHROME_HEIGHT: f32 = 110.0;

fn window_size(picture: &Picture) -> iced::Size {
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    let scale = (MAX_WINDOW.0 / width).min(MAX_WINDOW.1 / height).min(1.0);
    iced::Size::new(
        (width * scale + 24.0).max(MIN_WINDOW.0),
        (height * scale + CHROME_HEIGHT).max(MIN_WINDOW.1),
    )
}

fn usage() -> ExitCode {
    eprintln!("usage: dots-annotate <picture> | --version");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = match args.as_slice() {
        [flag] if flag == "--version" => {
            println!("dots-annotate {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        [path] if !path.starts_with('-') => PathBuf::from(path),
        _ => return usage(),
    };
    let picture = match Picture::open(&path) {
        Ok(picture) => picture,
        Err(error) => {
            eprintln!("dots-annotate: {error}");
            return ExitCode::FAILURE;
        }
    };
    let size = window_size(&picture);
    let accent = style::accent_from(&output::home().join(".config/quickshell/settings"));
    let result = iced::application(
        move || App::new(path.clone(), picture.clone(), accent, size.width),
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    .subscription(App::subscription)
    .default_font(style::FONT)
    .window(iced::window::Settings {
        size,
        // Wayland app id: matches dots-annotate.desktop and the float rule in rules.lua.
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "dots-annotate".to_string(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dots-annotate: {error}");
            ExitCode::FAILURE
        }
    }
}
