//! Settings app for the Hyprland dots. See apps/settings/README.md.

mod about;
mod airpods;
mod app;
mod appearance;
mod args;
mod arrangement;
mod audio;
mod backup;
mod bluetooth;
mod calendar;
mod camera;
mod camfeed;
mod changed;
mod cli;
mod controls;
mod defaultapps;
mod displays;
mod evdev;
mod fingerprint;
mod firmware;
mod flatpak;
mod focus;
mod fonts;
mod gaming;
mod hardware;
mod hiddenapps;
mod hypr;
mod hyprpage;
mod icons;
mod idle;
mod index;
mod infocache;
mod infoview;
mod keyboard;
mod keymap;
mod keymapview;
mod keysearch;
mod locktab;
mod memory;
mod monitors;
mod mouse;
mod network;
mod notifapps;
mod ocr;
mod onedrive;
mod optional;
mod palette;
mod placement;
mod popover;
mod power;
mod powertab;
mod privacy;
mod proton;
mod region;
mod resolutions;
mod reveal;
mod schema;
mod schemajson;
mod search;
mod services;
mod sharing;
mod shortcuts;
mod sidebar;
mod snapshots;
mod soundtest;
mod startup;
mod store;
mod style;
mod sync;
mod sysinfo;
mod system;
mod sysunits;
mod tailscale;
mod themes;
mod thunderbolt;
mod timeshift;
mod ui;
mod units;
mod updates;
mod users;
mod vnc;
mod vpn;
mod widest;
mod windowrules;
mod windows;
mod xkb;

use std::process::ExitCode;

use app::App;
use args::Command;
use store::Store;

fn main() -> ExitCode {
    let (panel, search, at) = match args::parse(std::env::args().skip(1)) {
        Ok(Command::Open { panel, search, at }) => (panel, search, at),
        Ok(Command::ListPanels) => {
            for p in schema::PANELS {
                println!("{}\t{}", p.id, p.title);
            }
            return ExitCode::SUCCESS;
        }
        Ok(Command::Schema) => {
            println!("{}", schemajson::schema());
            return ExitCode::SUCCESS;
        }
        Ok(Command::Index) => {
            println!("{}", index::json());
            return ExitCode::SUCCESS;
        }
        Ok(Command::Get(key)) => {
            return report(cli::get(&Store::new(Store::default_dir()), key.as_deref()).map(|out| print!("{out}")));
        }
        Ok(Command::Set(key, value)) => {
            return report(cli::set(&Store::new(Store::default_dir()), &key, &value));
        }
        Ok(Command::Export(file)) => {
            return report(backup::export_to(std::path::Path::new(&file), &Store::default_dir()));
        }
        Ok(Command::Import(file)) => return report(cli::import(std::path::Path::new(&file))),
        Ok(Command::Help) => {
            print!("{}", args::usage());
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("settings: {e}");
            eprint!("{}", args::usage());
            return ExitCode::from(2);
        }
    };

    let result = iced::application(
        move || App::new(panel, search.clone(), at, Store::new(Store::default_dir())),
        App::update,
        App::view,
    )
    .title(App::title)
    .theme(App::theme)
    .subscription(App::subscription)
    .default_font(style::FONT)
    .window(iced::window::Settings {
        size: iced::Size::new(1000.0, 680.0),
        // Wayland app id: matches dots-settings.desktop for the icon and name.
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "dots-settings".to_string(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("settings: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Exit status for a command-line action: errors go to stderr, exit 1.
fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("settings: {e}");
            ExitCode::FAILURE
        }
    }
}
