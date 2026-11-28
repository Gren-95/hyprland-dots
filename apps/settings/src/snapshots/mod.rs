//! Snapshots section of the Updates panel: Timeshift (timeshift.rs). The
//! schedule, mode and device come from Timeshift's settings file, readable
//! without a password; the list, and every action, ask for the
//! administrator password once (pkexec). An action runs `timeshift` and
//! then `timeshift --list` in the same pkexec call, so the list is fresh
//! without asking again; its output is shown line by line while it runs
//! (rsync reports its progress). A restore restarts the computer when it is
//! done. The section is missing without Timeshift.

use std::io::Read;
use std::process::{Command, Stdio};

use iced::Task;
use iced::futures::channel::mpsc;

use crate::system::{self, args};
use crate::timeshift::{self, Config, Device, Listing};

mod view;

/// "Keep N" choices for the schedule.
const KEEP: &[&str] = &[
    "Keep 1", "Keep 2", "Keep 3", "Keep 4", "Keep 5", "Keep 6", "Keep 7", "Keep 8", "Keep 9", "Keep 10",
];

/// What a running action reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// One line (or one progress update) of its output.
    Line(String),
    /// It ended: Ok holds all its output.
    Ended(Result<String, String>),
}

/// Split output on new lines and on carriage returns (rsync redraws its
/// progress line with \r).
pub fn split_output(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

/// Run `timeshift <action>` and then `timeshift --list` as root, reporting
/// each line.
fn run(action: Vec<String>) -> Task<Msg> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        let mut command = Command::new("pkexec");
        command
            .args(["sh", "-c", "timeshift \"$@\" && timeshift --list", "sh"])
            .args(&action)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.unbounded_send(Event::Ended(Err(format!("could not run pkexec: {e}"))));
                return;
            }
        };
        let stderr = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut out = Vec::new();
                let _ = pipe.read_to_end(&mut out);
                out
            })
        });
        let mut all = Vec::new();
        if let Some(mut pipe) = child.stdout.take() {
            let mut buf = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                all.extend_from_slice(&buf[..n]);
                if let Some(last) = split_output(&buf[..n]).pop() {
                    let _ = tx.unbounded_send(Event::Line(last));
                }
            }
        }
        let status = child.wait();
        let err = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
        let out = String::from_utf8_lossy(&all).into_owned();
        let result = match status {
            Ok(s) if s.success() => Ok(out),
            _ => {
                let said = split_output(&err).pop().or_else(|| split_output(&all).pop());
                Err(said.unwrap_or_else(|| "timeshift failed".into()))
            }
        };
        let _ = tx.unbounded_send(Event::Ended(result));
    });
    Task::run(rx, Msg::Progress)
}

/// A snapshot waiting for its restore to be confirmed.
#[derive(Debug, Clone)]
struct Restore {
    name: String,
    /// Reinstall the bootloader (rsync mode).
    grub: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Doing {
    List,
    Create,
    Delete(String),
    DeleteAll,
    Restore,
    Save,
}

impl Doing {
    fn words(&self) -> &'static str {
        match self {
            Doing::List => "Listing",
            Doing::Create => "Creating a snapshot",
            Doing::Delete(_) => "Deleting",
            Doing::DeleteAll => "Deleting every snapshot",
            Doing::Restore => "Restoring",
            Doing::Save => "Saving the schedule",
        }
    }
}

#[derive(Default)]
pub struct State {
    config: Option<Result<Config, String>>,
    devices: Vec<Device>,
    /// The devices for the draft's mode, and their words.
    device_labels: Vec<(String, String)>,
    listing: Option<Listing>,
    doing: Option<Doing>,
    progress: String,
    /// The comment typed for a new snapshot, while the form is open.
    comment: Option<String>,
    /// Snapshot whose Delete was pressed once.
    confirming: Option<String>,
    /// Presses of Delete all so far: it deletes on the third.
    confirm_all: u8,
    restoring: Option<Restore>,
    schedule_open: bool,
    draft: Option<Config>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<Config, String>, Vec<Device>),
    List,
    StartCreate,
    Comment(String),
    CancelCreate,
    Create,
    Delete(String),
    DeleteAll,
    StartRestore(String),
    Grub(bool),
    CancelRestore,
    Restore,
    Progress(Event),
    ToggleSchedule,
    Level(&'static str, bool),
    Keep(&'static str, u32),
    Btrfs(bool),
    Device(String),
    CancelSchedule,
    SaveSchedule,
    Saved(Result<(), String>),
}

impl State {
    fn config(&self) -> Option<&Config> {
        self.config.as_ref().and_then(|c| c.as_ref().ok())
    }

    fn start(&mut self, doing: Doing, action: Vec<String>) -> Task<Msg> {
        self.doing = Some(doing);
        self.progress.clear();
        self.error = None;
        self.confirming = None;
        self.confirm_all = 0;
        run(action)
    }

    /// The device choices for the draft's mode.
    fn label_devices(&mut self) {
        let btrfs = self.draft.as_ref().is_some_and(Config::btrfs);
        self.device_labels = timeshift::usable(&self.devices, btrfs)
            .into_iter()
            .map(|d| (d.uuid.clone(), d.describe()))
            .collect();
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                if !timeshift::installed() {
                    return Task::none();
                }
                return Task::perform(
                    system::spawn(|| (timeshift::read_config(), timeshift::read_devices())),
                    |r| {
                        let (config, devices) = r.unwrap_or_else(|| (Err("stopped unexpectedly".into()), Vec::new()));
                        Msg::Loaded(config, devices)
                    },
                );
            }
            Msg::Loaded(config, devices) => {
                self.config = Some(config);
                self.devices = devices;
                self.label_devices();
            }
            Msg::List => {
                // An action without its own step: listing is the second half.
                self.doing = Some(Doing::List);
                self.progress.clear();
                self.error = None;
                return run(args(&["--version"]));
            }
            Msg::StartCreate => self.comment = Some(String::new()),
            Msg::Comment(t) => self.comment = Some(t),
            Msg::CancelCreate => self.comment = None,
            Msg::Create => {
                let comment = self.comment.take().unwrap_or_default();
                let mut action = args(&["--create", "--scripted", "--tags", "O"]);
                if !comment.trim().is_empty() {
                    action.extend(args(&["--comments", comment.trim()]));
                }
                return self.start(Doing::Create, action);
            }
            Msg::Delete(name) => {
                if self.confirming.as_ref() != Some(&name) {
                    self.confirming = Some(name);
                    return Task::none();
                }
                let action = args(&["--delete", "--snapshot", &name, "--scripted"]);
                return self.start(Doing::Delete(name), action);
            }
            Msg::DeleteAll => {
                self.confirm_all += 1;
                if self.confirm_all < 3 {
                    return Task::none();
                }
                return self.start(Doing::DeleteAll, args(&["--delete-all", "--scripted"]));
            }
            Msg::StartRestore(name) => {
                self.confirming = None;
                self.restoring = Some(Restore { name, grub: true });
            }
            Msg::Grub(on) => {
                if let Some(r) = self.restoring.as_mut() {
                    r.grub = on;
                }
            }
            Msg::CancelRestore => self.restoring = None,
            Msg::Restore => {
                let Some(r) = self.restoring.take() else {
                    return Task::none();
                };
                let mut action = args(&["--restore", "--snapshot", &r.name, "--scripted", "--yes"]);
                // Btrfs mode does not touch the bootloader.
                if !r.grub || self.config().is_some_and(Config::btrfs) {
                    action.push("--skip-grub".into());
                }
                return self.start(Doing::Restore, action);
            }
            Msg::Progress(Event::Line(line)) => self.progress = line,
            Msg::Progress(Event::Ended(result)) => {
                let doing = self.doing.take();
                self.progress.clear();
                match result {
                    Ok(_) if doing == Some(Doing::Restore) => {
                        // The confirmation said so: the restore takes effect
                        // on the next start.
                        return Task::perform(system::run("systemctl", args(&["reboot"]), None), |r| {
                            Msg::Saved(r.map(|_| ()))
                        });
                    }
                    Ok(out) => self.listing = Some(timeshift::parse_listing(&out)),
                    Err(e) => {
                        let what = doing.as_ref().map_or("Timeshift", Doing::words);
                        self.error = Some(format!("{what} failed: {}", system::polkit_error(&e)));
                    }
                }
            }
            Msg::ToggleSchedule => {
                self.schedule_open = !self.schedule_open;
                self.draft = self.config().cloned();
                self.label_devices();
            }
            Msg::Level(level, on) => {
                if let Some(d) = self.draft.as_mut() {
                    d.set_scheduled(level, on);
                }
            }
            Msg::Keep(level, n) => {
                if let Some(d) = self.draft.as_mut() {
                    d.set_count(level, n);
                }
            }
            Msg::Btrfs(on) => {
                if let Some(d) = self.draft.as_mut() {
                    d.set_btrfs(on);
                }
                self.label_devices();
            }
            Msg::Device(uuid) => {
                if let Some(d) = self.draft.as_mut() {
                    d.set_device(&uuid);
                }
            }
            Msg::CancelSchedule => {
                self.draft = self.config().cloned();
                self.label_devices();
            }
            Msg::SaveSchedule => {
                let Some(draft) = self.draft.clone() else {
                    return Task::none();
                };
                self.doing = Some(Doing::Save);
                self.error = None;
                return Task::perform(
                    system::run("pkexec", args(&["tee", timeshift::CONFIG]), Some(draft.to_text())),
                    |r| Msg::Saved(r.map(|_| ())),
                );
            }
            Msg::Saved(r) => {
                self.doing = None;
                match r {
                    Ok(()) => return self.update(Msg::Load),
                    Err(e) => self.error = Some(system::polkit_error(&e)),
                }
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_progress_lines() {
        assert_eq!(
            split_output(b"Synching files...\r 10.0% complete\r 20.5% complete\nDone\n"),
            vec!["Synching files...", "10.0% complete", "20.5% complete", "Done"]
        );
        assert!(split_output(b"\n\r\n").is_empty());
    }
}
