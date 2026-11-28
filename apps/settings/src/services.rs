//! Services panel: what runs in the background, from one probe
//! (scripts/services-status.sh).
//! Dotwatch shows whether it runs and can be started or restarted (the
//! systemd user units are units.rs, the autostart apps startup.rs);
//! the on-demand services have a switch, through the same toggle scripts
//! Quick Actions uses. The scheduled syncs are drawn on the Sync panel. Remote access is on the
//! Sharing panel (sharing.rs).

use iced::{Element, Task};
use lucide_iced::bytes as ico;

use crate::style::Action;
use crate::system;
use crate::ui;

struct Daemon {
    key: &'static str,
    label: &'static str,
    detail: &'static str,
    /// The script that starts it, run detached (it outlives this app).
    script: &'static str,
}

/// Started at login by restart.sh rather than as a systemd unit (those are
/// in units.rs).
const DAEMONS: &[Daemon] = &[Daemon {
    key: "dotwatch",
    label: "Dotwatch",
    detail: "Reloads dotfiles when they are edited",
    script: "dotwatch.sh",
}];

/// A service with an on/off switch: (key, label, detail, toggle script and
/// its arguments).
struct Switchable {
    key: &'static str,
    label: &'static str,
    detail: &'static str,
    toggle: &'static [&'static str],
    /// The script, and its arguments, that run it once now (Sync now), for
    /// scheduled ones.
    run_now: Option<&'static [&'static str]>,
    /// The folder it syncs: (setting, default), for the open-folder button.
    folder: Option<(&'static str, &'static str)>,
}

const SCHEDULED: &[Switchable] = &[
    Switchable {
        key: "immich",
        label: "Immich sync",
        detail: "Photos, every hour",
        toggle: &["sync-toggle.sh", "toggle", "immich"],
        run_now: Some(&["immich-sync.sh"]),
        folder: Some(("immich-folder", "~/Pictures")),
    },
    Switchable {
        key: "jellyfin",
        label: "Jellyfin sync",
        detail: "Music, every day",
        toggle: &["sync-toggle.sh", "toggle", "jellyfin"],
        run_now: Some(&["jellyfin-music-sync.sh"]),
        folder: Some(("jellyfin-folder", "~/Music")),
    },
    // The login, the last result and Stop are in the OneDrive section below.
    Switchable {
        key: "onedrive",
        label: "OneDrive sync",
        detail: "Files, every hour; off syncs only by hand",
        toggle: &["sync-toggle.sh", "toggle", "onedrive"],
        run_now: Some(&["onedrive-sync.sh", "run"]),
        folder: Some(("onedrive-folder", "~/OneDrive")),
    },
];

const ON_DEMAND: &[Switchable] = &[
    Switchable {
        key: "winvm",
        label: "Windows VM",
        detail: "The WinApps container",
        toggle: &["winvm-toggle.sh", "toggle"],
        run_now: None,
        folder: None,
    },
    Switchable {
        key: "games-browser",
        label: "Games browser",
        detail: "Web page of the games library on port 8080",
        toggle: &["games-browser-toggle.sh", "toggle"],
        run_now: None,
        folder: None,
    },
];

const GAMES_BROWSER_URL: &str = "http://127.0.0.1:8080/";

/// `services-status.sh`: "key=value " pairs on one line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pairs: Vec<(String, String)>,
    /// When the Jellyfin timer fires next, as "Thu 03:00" (filled in by the
    /// probe, not while drawing).
    pub jellyfin_next: String,
}

impl Status {
    pub fn parse(line: &str) -> Status {
        let pairs = line
            .split_whitespace()
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Status {
            pairs,
            jellyfin_next: String::new(),
        }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn up(&self, key: &str) -> bool {
        self.get(key) == Some("1")
    }

    /// When the Jellyfin timer fires next, as Unix time.
    pub fn jellyfin_next(&self) -> Option<u64> {
        self.get("jfnext").and_then(|v| v.parse().ok()).filter(|t| *t > 0)
    }
}

fn script(name: &str) -> String {
    crate::store::home()
        .join(".config/scripts")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn probe() -> Status {
    let mut st =
        Status::parse(&system::run_blocking("bash", &[script("services-status.sh")], None).unwrap_or_default());
    if let Some(next) = st.jellyfin_next() {
        st.jellyfin_next = next_run(next);
    }
    st
}

/// Start a script (and its arguments) detached, so it runs on when the window closes.
fn start(list: &'static [&'static str]) -> Result<(), String> {
    let Some((name, rest)) = list.split_first() else {
        return Ok(());
    };
    std::process::Command::new("setsid")
        .args(["-f", "bash", &script(name)])
        .args(rest)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| s.success().then_some(()).ok_or_else(|| format!("{name} did not start")))
}

/// A folder setting as a path: `~` and paths relative to the home folder
/// resolved, the default when unset.
pub fn folder_path(value: Option<&str>, default: &str) -> std::path::PathBuf {
    let value = value.map(str::trim).filter(|v| !v.is_empty()).unwrap_or(default);
    let home = crate::store::home();
    match value.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None if value.starts_with('/') => std::path::PathBuf::from(value),
        None => home.join(value),
    }
}

/// Open a sync's folder in the file manager.
fn open_folder(file: &'static str, default: &'static str) -> Result<(), String> {
    let store = crate::store::Store::new(crate::store::Store::default_dir());
    let value = match store.read(file, crate::store::Kind::Text) {
        Some(crate::store::Value::Text(t)) => Some(t),
        _ => None,
    };
    let path = folder_path(value.as_deref(), default);
    if !path.is_dir() {
        return Err(format!("{} does not exist yet", path.display()));
    }
    system::run_blocking("xdg-open", &[path.to_string_lossy().into_owned()], None).map(|_| ())
}

#[derive(Default)]
pub struct State {
    status: Option<Status>,
    /// The service being switched, until the next probe shows it.
    busy: Option<&'static str>,
    note: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Refresh,
    Refreshed(Status),
    Start(usize),
    Toggle(&'static str),
    /// Run a scheduled sync once now, detached.
    RunNow(&'static [&'static str]),
    /// Open a sync's folder: (setting, default).
    OpenFolder(&'static str, &'static str),
    OpenGamesBrowser,
    Done(Result<(), String>),
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Refresh => return Task::perform(system::spawn(probe), |s| Msg::Refreshed(s.unwrap_or_default())),
            Msg::Refreshed(s) => {
                self.status = Some(s);
                self.busy = None;
            }
            Msg::Start(i) => {
                let daemon = &DAEMONS[i];
                self.busy = Some(daemon.key);
                let list = std::slice::from_ref(&daemon.script);
                return Task::perform(system::spawn(move || start(list)), |r| {
                    Msg::Done(r.unwrap_or_else(|| Err("starting stopped unexpectedly".into())))
                });
            }
            Msg::Toggle(key) => {
                let Some(s) = SCHEDULED.iter().chain(ON_DEMAND).find(|s| s.key == key) else {
                    return Task::none();
                };
                self.busy = Some(key);
                let mut list = vec![script(s.toggle[0])];
                list.extend(s.toggle[1..].iter().map(|a| a.to_string()));
                return Task::perform(system::run("bash", list, None), |r| Msg::Done(r.map(|_| ())));
            }
            Msg::RunNow(list) => {
                self.note = Some("Syncing in the background; a notification tells how it went".into());
                return Task::perform(system::spawn(move || start(list)), |r| {
                    Msg::Done(r.unwrap_or_else(|| Err("starting stopped unexpectedly".into())))
                });
            }
            Msg::OpenFolder(file, default) => {
                return Task::perform(system::spawn(move || open_folder(file, default)), |r| {
                    Msg::Done(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::OpenGamesBrowser => {
                return Task::perform(system::run("xdg-open", vec![GAMES_BROWSER_URL.into()], None), |r| {
                    Msg::Done(r.map(|_| ()))
                });
            }
            Msg::Done(r) => {
                self.error = r.err();
                return self.update(Msg::Refresh);
            }
        }
        Task::none()
    }

    pub fn daemon_rows(&self) -> Vec<Element<'_, Msg>> {
        let Some(st) = &self.status else {
            return vec![ui::note("Looking…")];
        };
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        for (i, d) in DAEMONS.iter().enumerate() {
            let up = st.up(d.key);
            let busy = self.busy == Some(d.key);
            let detail = if busy {
                "Starting…".to_string()
            } else if up {
                format!("Running · {}", d.detail)
            } else {
                format!("Stopped · {}", d.detail)
            };
            let label = if up { "Restart" } else { "Start" };
            let kind = if up { Action::Normal } else { Action::Primary };
            rows.push(ui::item(
                if up { ico::CIRCLE_CHECK } else { ico::CIRCLE_X },
                d.label.into(),
                detail,
                vec![ui::icon_action(
                    if up { ico::ROTATE_CW } else { ico::PLAY },
                    label,
                    (!busy).then_some(Msg::Start(i)),
                    kind,
                )],
            ));
        }
        rows
    }

    fn switch_rows(&self, list: &'static [Switchable]) -> Vec<Element<'_, Msg>> {
        let Some(st) = &self.status else {
            return vec![ui::note("Looking…")];
        };
        let mut rows = Vec::new();
        for s in list {
            // The OneDrive row needs its client.
            if s.key == "onedrive" && !crate::hardware::now().onedrive {
                continue;
            }
            let on = st.up(s.key);
            let busy = self.busy == Some(s.key);
            let mut detail = s.detail.to_string();
            if s.key == "jellyfin" && on && !st.jellyfin_next.is_empty() {
                detail = format!("{detail} · next {}", st.jellyfin_next);
            }
            if busy {
                detail = "Switching…".into();
            }
            let key = s.key;
            let mut controls = Vec::new();
            if let Some((file, default)) = s.folder {
                controls.push(ui::icon_action(
                    ico::FOLDER_OPEN,
                    "Open the folder",
                    Some(Msg::OpenFolder(file, default)),
                    Action::Normal,
                ));
            }
            if let Some(list) = s.run_now {
                controls.push(ui::icon_action(
                    ico::REFRESH_CW,
                    "Sync now",
                    Some(Msg::RunNow(list)),
                    Action::Normal,
                ));
            }
            if key == "games-browser" && on {
                controls.push(ui::icon_action(
                    ico::ARROW_UP_RIGHT,
                    "Open the games browser",
                    Some(Msg::OpenGamesBrowser),
                    Action::Normal,
                ));
            }
            controls.push(ui::switch(on, (!busy).then_some(move |_| Msg::Toggle(key))));
            rows.push(ui::item(service_glyph(key), s.label.into(), detail, controls));
        }
        rows
    }

    /// The syncs, for the Sync panel (with a note after Sync now).
    pub fn scheduled_rows(&self) -> Vec<Element<'_, Msg>> {
        let mut rows = Vec::new();
        if let Some(n) = &self.note {
            rows.push(ui::note(n.clone()));
        }
        rows.extend(self.switch_rows(SCHEDULED));
        rows
    }

    pub fn on_demand_rows(&self) -> Vec<Element<'_, Msg>> {
        self.switch_rows(ON_DEMAND)
    }
}

fn service_glyph(key: &str) -> ui::Icon {
    match key {
        "immich" => ico::IMAGES,
        "jellyfin" => ico::AUDIO_LINES,
        "onedrive" => ico::CLOUD,
        "winvm" => ico::APP_WINDOW,
        _ => ico::GAMEPAD_2,
    }
}

/// A Unix time as "Thu 03:00" in local time.
fn next_run(secs: u64) -> String {
    system::run_blocking("date", &system::args(&["-d", &format!("@{secs}"), "+%a %H:%M"]), None)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_folder_settings() {
        let home = crate::store::home();
        assert_eq!(folder_path(Some("~/OneDrive"), "~/x"), home.join("OneDrive"));
        assert_eq!(folder_path(Some("Music"), "~/x"), home.join("Music"));
        assert_eq!(
            folder_path(Some("/mnt/DATA/Photos"), "~/x"),
            std::path::PathBuf::from("/mnt/DATA/Photos")
        );
        assert_eq!(folder_path(Some("  "), "~/Pictures"), home.join("Pictures"));
        assert_eq!(folder_path(None, "~/Pictures"), home.join("Pictures"));
    }

    #[test]
    fn reads_the_probe() {
        let st =
            Status::parse("battery-notify=1 power-auto=0 dotwatch=1 wayvnc=0 immich=1 jellyfin=1 jfnext=1795200000\n");
        assert!(st.up("battery-notify") && !st.up("power-auto") && st.up("immich"));
        assert!(!st.up("missing"));
        assert_eq!(st.jellyfin_next(), Some(1_795_200_000));
        assert_eq!(Status::parse("jfnext=0").jellyfin_next(), None);
    }
}
