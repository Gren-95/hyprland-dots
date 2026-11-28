//! OneDrive section of the Sync panel: config/scripts/onedrive-sync.sh runs
//! the onedrive client, two ways, for the whole OneDrive (Sync now and the
//! hourly switch are on the OneDrive row of the Syncs list, services.rs).
//! The row here says whether the account is logged in, whether a sync runs
//! and how the last one ended, with its log and Stop; Log in opens a
//! terminal for the Microsoft login. The panel's polling keeps it current.

use iced::{Element, Task};
use lucide_iced::bytes as ico;

use crate::store::home;
use crate::style::Action;
use crate::system::{self, args};
use crate::ui;

fn script() -> String {
    home()
        .join(".config/scripts/onedrive-sync.sh")
        .to_string_lossy()
        .into_owned()
}

fn log_file() -> String {
    home().join(".cache/onedrive-sync.log").to_string_lossy().into_owned()
}

/// `onedrive-sync.sh status`: key=value lines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub installed: bool,
    pub logged_in: bool,
    pub running: bool,
    pub dir: String,
    /// When the last sync ended (unix time).
    pub time: Option<u64>,
    pub ok: bool,
    pub summary: String,
}

pub fn parse_status(out: &str) -> Status {
    let get = |key: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    Status {
        installed: get("installed") == "1",
        logged_in: get("loggedin") == "1",
        running: get("running") == "1",
        dir: get("dir"),
        time: get("time").parse().ok(),
        ok: get("result") == "ok",
        summary: get("summary"),
    }
}

/// The status, with the last sync's time in words ("Sat 28 Nov 23:58").
fn read() -> Result<(Status, String), String> {
    let status = parse_status(&system::run_blocking("bash", &[script(), "status".into()], None)?);
    let when = match status.time {
        Some(t) => system::run_blocking("date", &args(&["-d", &format!("@{t}"), "+%a %d %b %H:%M"]), None)?
            .trim()
            .to_string(),
        None => String::new(),
    };
    Ok((status, when))
}

#[derive(Default)]
pub struct State {
    status: Option<Status>,
    when: String,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<(Status, String), String>),
    /// Run the script with this argument: run, login or stop.
    Script(&'static str),
    Open(String),
    Done(Result<(), String>),
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                return Task::perform(system::spawn(read), |r| {
                    Msg::Loaded(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::Loaded(Ok((status, when))) => {
                self.status = Some(status);
                self.when = when;
            }
            Msg::Loaded(Err(e)) => self.error = Some(format!("Could not read the OneDrive state: {e}")),
            Msg::Script(what) => {
                self.error = None;
                // Detached: a sync goes on when the window closes.
                let list = vec!["-f".into(), "bash".into(), script(), what.into()];
                return Task::perform(system::run("setsid", list, None), |r| Msg::Done(r.map(|_| ())));
            }
            Msg::Open(path) => {
                return Task::perform(system::run("xdg-open", vec![path], None), |r| Msg::Done(r.map(|_| ())));
            }
            Msg::Done(r) => {
                self.error = r.err().map(|e| format!("Could not start it: {e}"));
                return self.update(Msg::Load);
            }
        }
        Task::none()
    }

    /// The OneDrive rows, empty without the client.
    pub fn rows(&self) -> Vec<Element<'_, Msg>> {
        let Some(s) = self.status.as_ref().filter(|s| s.installed) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        if !s.logged_in {
            rows.push(ui::item(
                ico::CLOUD,
                "Account".into(),
                "Not logged in: Log in opens a terminal for the Microsoft login".into(),
                vec![ui::action("Log in", Some(Msg::Script("login")), Action::Primary)],
            ));
            return rows;
        }
        let detail = match (s.running, s.time) {
            (true, _) => "Syncing…".to_string(),
            (false, Some(_)) if s.ok => format!("Last synced {}: {}", self.when, s.summary),
            (false, Some(_)) => format!("Last sync failed {}: {}", self.when, s.summary),
            (false, None) => "Not synced yet".to_string(),
        };
        // Sync now and the folder are on the OneDrive row of the Syncs list.
        let mut controls = Vec::new();
        if s.time.is_some() {
            controls.push(ui::icon_action(
                ico::FILE_TEXT,
                "Open the log",
                Some(Msg::Open(log_file())),
                Action::Normal,
            ));
        }
        if s.running {
            controls.push(ui::action("Stop", Some(Msg::Script("stop")), Action::Normal));
        }
        rows.push(ui::item(ico::CLOUD, "OneDrive".into(), detail, controls));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_status() {
        let s = parse_status(
            "installed=1\nloggedin=1\nrunning=0\ndir=/srv/OneDrive\ntime=1795900000\nresult=ok\nsummary=3 downloaded, 1 uploaded, 0 deleted\n",
        );
        assert!(s.installed && s.logged_in && !s.running && s.ok);
        assert_eq!(s.dir, "/srv/OneDrive");
        assert_eq!(s.time, Some(1_795_900_000));
        assert_eq!(s.summary, "3 downloaded, 1 uploaded, 0 deleted");
        let fresh = parse_status("installed=1\nloggedin=0\nrunning=0\ndir=/x\ntime=\nresult=\nsummary=\n");
        assert!(!fresh.logged_in && fresh.time.is_none() && !fresh.ok);
        assert!(!parse_status("").installed);
    }
}
