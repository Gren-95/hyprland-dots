//! Fingerprint section of the Users panel: the fingers enrolled with fprintd
//! (`fprintd-list`), adding one (`fprintd-enroll`, its progress read line by
//! line) and deleting one (`fprintd-delete`). fprintd asks for the password
//! through polkit before it enrolls or deletes. The lock screen (dots-lock's
//! fingerprint auth) and password prompts (pam_fprintd) accept the fingers.
//! The section is missing when fprintd or a reader is.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use iced::futures::channel::mpsc;
use iced::{Element, Length, Task};
use lucide_iced::bytes as ico;

use crate::style::Action;
use crate::system::{self, args};
use crate::ui;

/// fprintd's finger names and their labels, in the order "Add a finger"
/// offers them.
pub const FINGERS: &[(&str, &str)] = &[
    ("right-index-finger", "Right index finger"),
    ("left-index-finger", "Left index finger"),
    ("right-thumb", "Right thumb"),
    ("left-thumb", "Left thumb"),
    ("right-middle-finger", "Right middle finger"),
    ("left-middle-finger", "Left middle finger"),
    ("right-ring-finger", "Right ring finger"),
    ("left-ring-finger", "Left ring finger"),
    ("right-little-finger", "Right little finger"),
    ("left-little-finger", "Left little finger"),
];

fn label(finger: &str) -> &'static str {
    FINGERS
        .iter()
        .find(|(name, _)| *name == finger)
        .map_or("Finger", |(_, label)| label)
}

/// What fprintd knows about this user.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// fprintd is not installed, or it found no reader.
    NoReader,
    Reader {
        /// D-Bus path of the reader, for its number of enroll stages.
        device: String,
        /// fprintd's names of the enrolled fingers.
        fingers: Vec<String>,
    },
}

/// `fprintd-list <user>` output: the reader's path and the enrolled fingers,
/// listed as ` - #0: right-index-finger`.
pub fn parse_list(out: &str) -> Reading {
    let Some(device) = out
        .lines()
        .find_map(|l| l.strip_prefix("Using device "))
        .map(|d| d.trim().to_string())
    else {
        return Reading::NoReader;
    };
    let fingers = out
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- #"))
        .filter_map(|l| l.split_once(": "))
        .map(|(_, finger)| finger.trim().to_string())
        .collect();
    Reading::Reader { device, fingers }
}

fn read() -> Reading {
    let user = std::env::var("USER").unwrap_or_default();
    // No fprintd, no reader ("No devices available") or no answer all mean
    // there is nothing to show.
    system::run_blocking("fprintd-list", &[user], None).map_or(Reading::NoReader, |out| parse_list(&out))
}

/// How many good touches the reader needs for one finger (`i 11`).
fn enroll_stages(device: &str) -> Option<u32> {
    let out = system::run_blocking(
        "busctl",
        &args(&[
            "--system",
            "get-property",
            "net.reactivated.Fprint",
            device,
            "net.reactivated.Fprint.Device",
            "num-enroll-stages",
        ]),
        None,
    )
    .ok()?;
    out.trim().strip_prefix("i ")?.parse().ok().filter(|n| *n > 0)
}

/// What a running enrollment reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// fprintd-enroll runs with this process id; the reader needs this many
    /// touches when known.
    Started(u32, Option<u32>),
    /// One `Enroll result: <status>` line.
    Status(String),
    /// fprintd-enroll ended: Err says why the finger was not enrolled.
    Ended(Result<(), String>),
}

/// Statuses that end an enrollment, and the words for the ones that fail.
fn failure(status: &str) -> Option<&'static str> {
    match status {
        "enroll-failed" => Some("The reader could not read the finger"),
        "enroll-duplicate" => Some("This finger is enrolled already"),
        "enroll-data-full" => Some("The reader has no room for another finger"),
        "enroll-disconnected" => Some("The reader was disconnected"),
        "enroll-unknown-error" => Some("The reader gave an unknown error"),
        _ => None,
    }
}

/// The instruction shown after a status that asks for another touch.
pub fn hint(status: &str) -> &'static str {
    match status {
        "enroll-stage-passed" => "Lift your finger and touch the reader again",
        "enroll-retry-scan" => "Not read, touch the reader again",
        "enroll-swipe-too-short" => "Swipe too short, try again",
        "enroll-finger-not-centered" => "Not centred, touch the middle of the reader",
        "enroll-remove-and-retry" => "Lift your finger, then touch the reader again",
        _ => "Touch the reader",
    }
}

/// Why fprintd-enroll ended without enrolling, from its last status and
/// output.
pub fn enroll_result(last_status: Option<&str>, output: &[String]) -> Result<(), String> {
    match last_status {
        Some("enroll-completed") => Ok(()),
        Some(status) if failure(status).is_some() => Err(failure(status).unwrap_or_default().into()),
        _ => {
            let said = output.iter().rev().find_map(|l| {
                l.strip_prefix("Impossible to enroll: ")
                    .or_else(|| l.strip_prefix("failed to claim device: "))
            });
            Err(said.map_or("Enrolling stopped".to_string(), |why| {
                if why.contains("PermissionDenied") || why.contains("Not Authorized") {
                    "The password was not given".to_string()
                } else {
                    why.trim().to_string()
                }
            }))
        }
    }
}

/// Run fprintd-enroll for `finger` on its own thread, reporting each line.
fn enroll(device: String, finger: &'static str) -> Task<Msg> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        let stages = enroll_stages(&device);
        let user = std::env::var("USER").unwrap_or_default();
        let child = Command::new("fprintd-enroll")
            .args(["-f", finger, &user])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.unbounded_send(Event::Ended(Err(format!("could not run fprintd-enroll: {e}"))));
                return;
            }
        };
        let _ = tx.unbounded_send(Event::Started(child.id(), stages));
        // Errors come on stderr; read it on the side so it cannot fill up.
        let stderr = child.stderr.take().map(|pipe| {
            std::thread::spawn(move || BufReader::new(pipe).lines().map_while(Result::ok).collect::<Vec<_>>())
        });
        let mut output = Vec::new();
        let mut last = None;
        if let Some(pipe) = child.stdout.take() {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(status) = line.strip_prefix("Enroll result: ") {
                    let status = status.trim().to_string();
                    let _ = tx.unbounded_send(Event::Status(status.clone()));
                    last = Some(status);
                }
                output.push(line);
            }
        }
        let _ = child.wait();
        output.extend(stderr.and_then(|t| t.join().ok()).unwrap_or_default());
        let _ = tx.unbounded_send(Event::Ended(enroll_result(last.as_deref(), &output)));
    });
    Task::run(rx, Msg::Progress)
}

/// An enrollment in progress.
#[derive(Debug, Clone)]
struct Enrolling {
    finger: &'static str,
    pid: Option<u32>,
    stages: Option<u32>,
    passed: u32,
    hint: &'static str,
    /// Cancel was pressed: the end that follows is not an error.
    cancelled: bool,
}

#[derive(Default)]
pub struct State {
    /// None until the first reading.
    reading: Option<Reading>,
    /// Index into the fingers not enrolled yet, for "Add a finger".
    pick: usize,
    enrolling: Option<Enrolling>,
    /// Finger whose Delete was pressed once; pressing it again deletes it.
    confirming: Option<String>,
    /// Finger being deleted.
    deleting: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Reading),
    Pick(usize),
    Enroll,
    Progress(Event),
    Cancel,
    Delete(String),
    Deleted(Result<(), String>),
}

impl State {
    /// The fingers "Add a finger" offers: every finger not enrolled yet.
    fn free(&self) -> Vec<&'static (&'static str, &'static str)> {
        let enrolled: &[String] = match &self.reading {
            Some(Reading::Reader { fingers, .. }) => fingers,
            _ => &[],
        };
        FINGERS
            .iter()
            .filter(|(name, _)| !enrolled.iter().any(|f| f == name))
            .collect()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                return Task::perform(system::spawn(read), |r| Msg::Loaded(r.unwrap_or(Reading::NoReader)));
            }
            Msg::Loaded(r) => {
                self.reading = Some(r);
                self.pick = self.pick.min(self.free().len().saturating_sub(1));
            }
            Msg::Pick(i) => self.pick = i,
            Msg::Enroll => {
                let Some(Reading::Reader { device, .. }) = &self.reading else {
                    return Task::none();
                };
                let Some((finger, _)) = self.free().get(self.pick).copied() else {
                    return Task::none();
                };
                self.error = None;
                self.confirming = None;
                self.enrolling = Some(Enrolling {
                    finger,
                    pid: None,
                    stages: None,
                    passed: 0,
                    hint: "Enter your password if asked, then touch the reader",
                    cancelled: false,
                });
                return enroll(device.clone(), finger);
            }
            Msg::Progress(event) => return self.progress(event),
            Msg::Cancel => {
                if let Some(e) = self.enrolling.as_mut()
                    && let Some(pid) = e.pid
                {
                    e.cancelled = true;
                    // fprintd lets go of the reader when its client ends.
                    return Task::perform(system::run("kill", vec![pid.to_string()], None), |_| Msg::Load);
                }
            }
            Msg::Delete(finger) => {
                if self.confirming.as_ref() != Some(&finger) {
                    self.confirming = Some(finger);
                    return Task::none();
                }
                self.confirming = None;
                self.error = None;
                self.deleting = Some(finger.clone());
                let user = std::env::var("USER").unwrap_or_default();
                return Task::perform(
                    system::run("fprintd-delete", vec![user, "-f".into(), finger], None),
                    |r| Msg::Deleted(r.map(|_| ())),
                );
            }
            Msg::Deleted(r) => {
                self.deleting = None;
                self.error = r.err().map(|e| system::polkit_error(&e));
                return self.update(Msg::Load);
            }
        }
        Task::none()
    }

    fn progress(&mut self, event: Event) -> Task<Msg> {
        let Some(e) = self.enrolling.as_mut() else {
            return Task::none();
        };
        match event {
            Event::Started(pid, stages) => {
                e.pid = Some(pid);
                e.stages = stages;
            }
            Event::Status(status) => {
                if status == "enroll-stage-passed" {
                    e.passed += 1;
                }
                e.hint = hint(&status);
            }
            Event::Ended(result) => {
                let cancelled = e.cancelled;
                self.enrolling = None;
                self.error = result
                    .err()
                    .filter(|_| !cancelled)
                    .map(|why| format!("Not enrolled: {why}"));
                return self.update(Msg::Load);
            }
        }
        Task::none()
    }

    /// The rows of the Fingerprint section, or None without a reader.
    pub fn rows(&self) -> Option<Vec<Element<'_, Msg>>> {
        let Some(Reading::Reader { fingers, .. }) = &self.reading else {
            return None;
        };
        let idle = self.enrolling.is_none() && self.deleting.is_none();
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        for finger in fingers {
            let control = if self.deleting.as_ref() == Some(finger) {
                ui::note("Working…")
            } else {
                ui::confirm_action(
                    ico::TRASH,
                    "Delete",
                    self.confirming.as_ref() == Some(finger),
                    idle.then(|| Msg::Delete(finger.clone())),
                )
            };
            rows.push(ui::item(
                ico::FINGERPRINT_PATTERN,
                label(finger).into(),
                String::new(),
                vec![control],
            ));
        }
        if fingers.is_empty() && self.enrolling.is_none() {
            rows.push(ui::note("No fingers enrolled"));
        }
        rows.push(self.add_row(idle));
        Some(rows)
    }

    /// "Add a finger" with a pick of the free fingers, or the enrollment
    /// under way.
    fn add_row(&self, idle: bool) -> Element<'_, Msg> {
        if let Some(e) = &self.enrolling {
            let count = match e.stages {
                Some(n) => format!(" · {} of {n}", e.passed.min(n)),
                None if e.passed > 0 => format!(" · {} done", e.passed),
                None => String::new(),
            };
            return ui::item(
                ico::SCAN,
                format!("Enrolling {}", label(e.finger).to_lowercase()),
                format!("{}{count}", e.hint),
                vec![ui::action("Cancel", e.pid.map(|_| Msg::Cancel), Action::Normal)],
            );
        }
        let free = self.free();
        if free.is_empty() {
            return ui::note("Every finger is enrolled");
        }
        let choices = free
            .iter()
            .enumerate()
            .map(|(i, (_, label))| (*label, i == self.pick, idle.then_some(Msg::Pick(i))))
            .collect();
        ui::item(
            ico::PLUS,
            "Add a finger".into(),
            "Unlocks the lock screen and answers password prompts".into(),
            vec![
                ui::select(choices, Length::Fixed(200.0)),
                ui::action("Enroll", idle.then_some(Msg::Enroll), Action::Primary),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_enrolled_fingers() {
        let out = "found 1 devices\nDevice at /net/reactivated/Fprint/Device/0\nUsing device /net/reactivated/Fprint/Device/0\nFingerprints for user ann on Broadcom Sensors (press):\n - #0: right-index-finger\n - #1: left-thumb\n";
        assert_eq!(
            parse_list(out),
            Reading::Reader {
                device: "/net/reactivated/Fprint/Device/0".into(),
                fingers: vec!["right-index-finger".into(), "left-thumb".into()],
            }
        );
        let none = "found 1 devices\nDevice at /net/reactivated/Fprint/Device/0\nUsing device /net/reactivated/Fprint/Device/0\nUser ann has no fingers enrolled for Broadcom Sensors.\n";
        assert_eq!(
            parse_list(none),
            Reading::Reader {
                device: "/net/reactivated/Fprint/Device/0".into(),
                fingers: vec![],
            }
        );
        assert_eq!(parse_list("No devices available\n"), Reading::NoReader);
    }

    #[test]
    fn tells_how_an_enrollment_ended() {
        assert_eq!(enroll_result(Some("enroll-completed"), &[]), Ok(()));
        assert_eq!(
            enroll_result(Some("enroll-duplicate"), &[]),
            Err("This finger is enrolled already".into())
        );
        let denied = vec![
            "Using device /net/reactivated/Fprint/Device/0".to_string(),
            "Impossible to enroll: GDBus.Error:net.reactivated.Fprint.Error.PermissionDenied: Not Authorized: net.reactivated.fprint.device.enroll".to_string(),
        ];
        assert_eq!(enroll_result(None, &denied), Err("The password was not given".into()));
        let busy = vec!["failed to claim device: Device was already claimed".to_string()];
        assert_eq!(enroll_result(None, &busy), Err("Device was already claimed".into()));
        assert_eq!(
            enroll_result(Some("enroll-stage-passed"), &[]),
            Err("Enrolling stopped".into())
        );
    }

    #[test]
    fn every_finger_has_a_label() {
        assert_eq!(FINGERS.len(), 10);
        assert_eq!(label("left-thumb"), "Left thumb");
        assert_eq!(
            hint("enroll-stage-passed"),
            "Lift your finger and touch the reader again"
        );
    }
}
