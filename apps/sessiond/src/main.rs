//! dots-sessiond: the session daemon of the Hyprland dots.
//!
//! It replaces the polling and monitor-wrapping shell scripts of the session and hypridle: it listens to D-Bus, the
//! sound server, the config folder and the compositor's idle timers, and acts on what changes.

mod battery;
mod bluetooth;
mod gamemode;
mod hold;
mod idle;
mod idle_notify;
mod logind;
mod media;
mod night;
mod notify;
mod power;
mod retry;
mod screensaver;
mod settings;
mod stream;
mod sync;
mod thunderbolt;
mod upower;
mod watch;
mod watchdir;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use notify::Notifier;
use power::Power;
use tokio::sync::{Notify, watch as channel};
use zbus::{Connection, connection};

/// A call the bus does not answer within this is given up, so a stuck service cannot hold a watcher forever.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// The buses, the notification service and the folders the watchers work with.
struct Session {
    home: PathBuf,
    session: Connection,
    system: Connection,
    notifier: Notifier,
    config_dir: PathBuf,
    settings_dir: PathBuf,
    runtime_dir: PathBuf,
}

impl Session {
    async fn connect() -> Result<Self, String> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
        let session = connect_bus(connection::Builder::session(), "session").await?;
        let system = connect_bus(connection::Builder::system(), "system").await?;
        let notifier = Notifier::connect(&session)
            .await
            .map_err(|error| format!("cannot reach the notification service: {error}"))?;
        Ok(Self {
            home: home.clone(),
            session,
            system,
            notifier,
            config_dir: home.join(".config"),
            settings_dir: settings::store_of(&home),
            runtime_dir: runtime_dir.into(),
        })
    }

    fn game(&self) -> gamemode::Game<'_> {
        gamemode::Game {
            system: &self.system,
            notifier: &self.notifier,
            settings_dir: &self.settings_dir,
            runtime_dir: &self.runtime_dir,
            home: &self.home,
        }
    }

    fn power(&self) -> Power<'_> {
        Power {
            system: &self.system,
            notifier: &self.notifier,
            settings_dir: &self.settings_dir,
            runtime_dir: &self.runtime_dir,
        }
    }
}

async fn connect_bus(builder: zbus::Result<connection::Builder<'_>>, name: &str) -> Result<Connection, String> {
    let unreachable = |error: zbus::Error| format!("cannot reach the {name} bus: {error}");
    builder
        .map_err(unreachable)?
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await
        .map_err(unreachable)
}

/// `dots-sessiond run`: starts the watchers. It ends only when the session cannot be set up (a bus that cannot be
/// reached, no `HOME`); systemd starts it again. A watcher that fails later (UPower restarting or timing out around a
/// resume, the sound server gone, inotify out of instances) says why on stderr and starts again after a few seconds by
/// itself, so that a failure that stays does not restart the others with it and leave the unit failed.
async fn run() -> Result<(), String> {
    let session = Session::connect().await?;
    let power = session.power();
    let (screensaver_held, screensaver_rx) = channel::channel(false);
    let (logind_held, logind_rx) = channel::channel(false);
    let idle_conf_saved = Notify::new();
    let (system, config_dir) = (&session.system, &session.config_dir);
    tokio::try_join!(
        battery::watch(system, &session.notifier, &session.settings_dir),
        power.watch(),
        bluetooth::watch(&session.notifier),
        watch::watch(&session.notifier, config_dir, &idle_conf_saved),
        retry::forever("ScreenSaver", retry::DELAY, || screensaver::serve(
            &session.session,
            screensaver_held.clone()
        )),
        retry::forever("logind inhibitors", retry::DELAY, || logind::watch_inhibitors(
            system,
            &logind_held
        )),
        retry::forever("session lock", retry::DELAY, || logind::watch_lock(system, config_dir)),
        retry::forever("sleep", retry::DELAY, || logind::watch_sleep(system)),
        thunderbolt::watch(system, &session.notifier, &session.home),
        retry::forever("idle", retry::DELAY, || idle_notify::watch(
            config_dir,
            &idle_conf_saved,
            screensaver_rx.clone(),
            logind_rx.clone()
        )),
    )
    .map(drop)
}

/// `dots-sessiond power-once`: applies the power profile policy now and exits.
async fn power_once() -> Result<(), String> {
    Session::connect().await?.power().once().await
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime starts")
}

fn block_on(task: impl Future<Output = Result<(), String>>) -> ExitCode {
    match runtime().block_on(task) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dots-sessiond: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("dots-sessiond {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        None | Some("run") => block_on(run()),
        Some("power-once") => block_on(power_once()),
        Some("gamemode") => gamemode_main(&args[1..]),
        Some("sync") => sync_main(&args[1..]),
        Some("night") => night_main(&args[1..]),
        Some("hold") => hold_main(&args[1..]),
        Some("media") => media_main(&args[1..]),
        Some("notify") => notify_main(&args[1..]),
        Some("watch-dir") => match &args[1..] {
            [dir] => match watchdir::run(std::path::Path::new(dir)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("dots-sessiond: {error}");
                    ExitCode::FAILURE
                }
            },
            _ => wrong_use(watchdir::USAGE),
        },
        Some("fix-audio") => match args.get(1) {
            Some(card) => block_on(bluetooth::fix_audio(card)),
            None => usage(),
        },
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "usage: dots-sessiond [--version | run | power-once | fix-audio <card> | gamemode <command> | sync <command> | \
         night <command> | hold <app> <reason> | media <command> | notify <args> | watch-dir <dir>]"
    );
    ExitCode::FAILURE
}

/// A command given wrong arguments: its usage, exit status 2 as the scripts had.
fn wrong_use(usage: &str) -> ExitCode {
    eprintln!("{usage}");
    ExitCode::from(2)
}

/// `dots-sessiond gamemode {toggle|on|off|status|feral}`.
fn gamemode_main(args: &[String]) -> ExitCode {
    let [command] = args else {
        return wrong_use(gamemode::USAGE);
    };
    let command = command.as_str();
    if command == "status" {
        // Only the state file: no bus needed, so the bar and the settings app can ask at any time.
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_default();
        let state = std::fs::read_to_string(runtime_dir.join("gamemode")).unwrap_or_default();
        let on = gamemode::State::parse(&state) != gamemode::State::Off;
        println!("{}", if on { "on" } else { "off" });
        return ExitCode::SUCCESS;
    }
    if !matches!(command, "toggle" | "on" | "off" | "feral") {
        return wrong_use(gamemode::USAGE);
    }
    block_on(async move {
        let session = Session::connect().await?;
        let game = session.game();
        match command {
            "on" => game.on().await,
            "off" => game.off().await,
            "feral" => game.feral().await,
            _ => game.toggle().await,
        }
    })
}

/// `dots-sessiond night {toggle|on|off|status|resume|apply}`, as night.sh took them.
fn night_main(args: &[String]) -> ExitCode {
    let [command] = args else {
        return wrong_use(night::USAGE);
    };
    let command = command.as_str();
    if command == "status" {
        println!(
            "{}",
            if night::installed() && night::is_on() {
                "on"
            } else {
                "off"
            }
        );
        return ExitCode::SUCCESS;
    }
    if !matches!(command, "toggle" | "on" | "off" | "resume" | "apply") {
        return wrong_use(night::USAGE);
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        eprintln!("dots-sessiond: HOME is not set");
        return ExitCode::FAILURE;
    };
    block_on(async move {
        let session = connect_bus(connection::Builder::session(), "session").await?;
        let notifier = Notifier::connect(&session)
            .await
            .map_err(|error| format!("cannot reach the notification service: {error}"))?;
        let settings_dir = settings::store_of(&home);
        let night = night::Night {
            notifier: &notifier,
            settings_dir: &settings_dir,
            hypr_dir: home.join(".config/hypr"),
        };
        night.command(command).await
    })
}

/// `dots-sessiond hold [--with-parent] <app> <reason>`.
fn hold_main(args: &[String]) -> ExitCode {
    let (with_parent, rest) = match args {
        [flag, rest @ ..] if flag == "--with-parent" => (true, rest),
        rest => (false, rest),
    };
    let [app, reason] = rest else {
        return wrong_use(hold::USAGE);
    };
    block_on(hold::hold(app, reason, with_parent))
}

/// `dots-sessiond media next|previous|play-pause|stop`.
fn media_main(args: &[String]) -> ExitCode {
    let Some(method) = args
        .first()
        .filter(|_| args.len() == 1)
        .and_then(|command| media::method(command))
    else {
        return wrong_use(media::USAGE);
    };
    block_on(media::command(method))
}

/// `dots-sessiond notify [-u urgency] [-a app] [-i icon] [-k key] [-t ms] <title> [body]`, as notify-send took them.
fn notify_main(args: &[String]) -> ExitCode {
    let Some(request) = notify::parse_request(args) else {
        return wrong_use(notify::USAGE);
    };
    block_on(async move {
        let session = connect_bus(connection::Builder::session(), "session").await?;
        let notifier = Notifier::connect(&session)
            .await
            .map_err(|error| format!("cannot reach the notification service: {error}"))?;
        notifier
            .send_as(&request.app, &request.notification, request.timeout_ms)
            .await
            .map_err(|error| format!("cannot show the notification: {error}"))
    })
}

/// `dots-sessiond sync <command> <kind> [schedule]`, as sync-toggle.sh, which it replaced, took them.
fn sync_main(args: &[String]) -> ExitCode {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        eprintln!("dots-sessiond: HOME is not set");
        return ExitCode::FAILURE;
    };
    match runtime().block_on(sync::command(args, &sync::Paths::of(&home))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(sync::Failure::Usage) => wrong_use(sync::USAGE),
        Err(sync::Failure::Error(error)) => {
            eprintln!("dots-sessiond sync: {error}");
            ExitCode::FAILURE
        }
    }
}
