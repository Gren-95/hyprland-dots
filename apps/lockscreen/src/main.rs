//! dots-lock: the session lock screen of the Hyprland dots.

mod app;
mod battery;
mod fingerprint;
mod look;
mod marker;
mod media;
mod options;
mod password;
mod probe;
mod status;
mod view;
mod weather;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => println!("dots-lock {}", env!("CARGO_PKG_VERSION")),
        Some("--fingerprint-test") => fingerprint_test(),
        Some("--preview") => exit_on_error(preview()),
        None => exit_on_error(lock()),
        _ => {
            eprintln!("usage: dots-lock [--version | --preview]");
            std::process::exit(1);
        }
    }
}

fn exit_on_error<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(error) = result {
        eprintln!("dots-lock: {error}");
        std::process::exit(1);
    }
}

/// Locks the session (ext-session-lock-v1), one surface per output. Returns
/// after an unlock; any error exits non-zero and the compositor keeps the
/// session locked.
fn lock() -> iced_sessionlock::Result {
    iced_sessionlock::application(app::App::new_lock, app::App::update, view::view_for)
        .subscription(app::App::subscription)
        .style(app::App::style)
        .default_font(look::FONT)
        .run()
}

/// The lock screen in a normal window, nothing locked.
fn preview() -> iced::Result {
    iced::application(|| app::App::new(app::Mode::Preview), app::App::update, view::view)
        .title("dots-lock preview")
        .subscription(app::App::subscription)
        .style(app::App::style)
        .default_font(look::FONT)
        .window_size(iced::Size::new(1920.0, 1080.0))
        .run()
}

/// Hidden: runs only the fingerprint driver and prints what the UI would
/// get, until a finger matches.
fn fingerprint_test() {
    use iced::futures::StreamExt;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async {
        let mut updates = std::pin::pin!(fingerprint::driver::updates());
        while let Some(update) = updates.next().await {
            println!("{update:?}");
        }
    });
}
