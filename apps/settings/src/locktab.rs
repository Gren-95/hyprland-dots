//! The Locking section on the Power & lock panel's Lock screen tab: the key
//! bind that locks (changed on Keyboard's key binds page), Lock now and
//! Preview, and a timed fingerprint test with dots-lock (apps/lockscreen).

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use iced::futures::channel::mpsc;
use iced::{Element, Task};
use lucide_iced::bytes as ico;

use crate::shortcuts::{self, Bind};
use crate::style::Action;
use crate::system;
use crate::ui;

/// The longest a fingerprint test runs; `timeout` stops dots-lock then, even
/// if the window was closed meanwhile.
const TEST_SECONDS: u32 = 20;

/// One line `dots-lock --fingerprint-test` prints: what the lock screen's
/// fingerprint line would show.
#[derive(Debug, Clone, PartialEq)]
pub enum TestLine {
    /// The fingerprint prompt; empty hides it.
    Prompt(String),
    /// A failed attempt.
    Fail(String),
    Matched,
}

/// A line of the test's output, printed as Rust debug text: `Prompt("…")`,
/// `Fail("…")` or `Matched`. Anything else is not for the row.
pub fn parse_line(line: &str) -> Option<TestLine> {
    let line = line.trim();
    if line == "Matched" {
        return Some(TestLine::Matched);
    }
    let quoted = |prefix: &str| {
        let inner = line.strip_prefix(prefix)?.strip_suffix(')')?;
        // Debug text quotes like JSON for everything the prompts hold.
        serde_json::from_str::<String>(inner)
            .ok()
            .or_else(|| Some(inner.trim_matches('"').to_string()))
    };
    if let Some(text) = quoted("Prompt(") {
        return Some(TestLine::Prompt(text));
    }
    quoted("Fail(").map(TestLine::Fail)
}

/// What a running test reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Line(TestLine),
    /// dots-lock ended: it was stopped at the time limit, or `why` it ended
    /// (its last error line) when it could not test.
    Ended {
        timed_out: bool,
        why: Option<String>,
    },
}

/// A test under way: the last thing the reader said.
#[derive(Debug, Clone, Default)]
struct Testing {
    last: Option<String>,
    matched: bool,
}

#[derive(Default)]
pub struct State {
    testing: Option<Testing>,
    /// How the last test ended.
    result: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Open Keyboard's key binds page on the lock bind (app.rs).
    ChangeShortcut,
    LockNow,
    Preview,
    Started(Result<(), String>),
    TestFingerprint,
    Test(Event),
}

fn home(path: &str) -> String {
    crate::store::home().join(path).to_string_lossy().into_owned()
}

/// Run a program detached (`setsid -f`), so it runs on when the window closes.
/// Its output goes nowhere: a pipe would stay open as long as it runs.
fn detached(program: String, args: &[&str]) -> Task<Msg> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let start = move || {
        Command::new("setsid")
            .arg("-f")
            .arg(&program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())
            .and_then(|s| {
                s.success()
                    .then_some(())
                    .ok_or_else(|| format!("{program} did not start"))
            })
    };
    Task::perform(system::spawn(start), |r| {
        Msg::Started(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
    })
}

/// `dots-lock --fingerprint-test` under `timeout`, each line reported.
fn fingerprint_test() -> Task<Msg> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        let child = Command::new("timeout")
            .arg(format!("{TEST_SECONDS}s"))
            .arg(home(".local/bin/dots-lock"))
            .arg("--fingerprint-test")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                let why = Some(format!("could not run dots-lock: {e}"));
                let _ = tx.unbounded_send(Event::Ended { timed_out: false, why });
                return;
            }
        };
        // Its log lines come on stderr; keep the last one for an error.
        let stderr = child
            .stderr
            .take()
            .map(|pipe| std::thread::spawn(move || BufReader::new(pipe).lines().map_while(Result::ok).last()));
        if let Some(pipe) = child.stdout.take() {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(line) = parse_line(&line) {
                    let _ = tx.unbounded_send(Event::Line(line));
                }
            }
        }
        let status = child.wait().ok();
        let last = stderr.and_then(|t| t.join().ok()).flatten();
        // timeout exits 124 when it stopped the test.
        let timed_out = status.and_then(|s| s.code()) == Some(124);
        let why = last.map(|l| l.trim_start_matches("fprint:").trim().to_string());
        let _ = tx.unbounded_send(Event::Ended { timed_out, why });
    });
    Task::run(rx, Msg::Test)
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            // Handled by app.rs, which owns the panels.
            Msg::ChangeShortcut => {}
            Msg::LockNow => {
                self.error = None;
                return detached("bash".into(), &[&home(".config/scripts/lock-screen.sh")]);
            }
            Msg::Preview => {
                self.error = None;
                return detached(home(".local/bin/dots-lock"), &["--preview"]);
            }
            Msg::Started(r) => self.error = r.err().map(|e| format!("Could not start it: {e}")),
            Msg::TestFingerprint if self.testing.is_none() => {
                self.result = None;
                self.testing = Some(Testing::default());
                return fingerprint_test();
            }
            Msg::TestFingerprint => {}
            Msg::Test(event) => self.progress(event),
        }
        Task::none()
    }

    fn progress(&mut self, event: Event) {
        let Some(t) = self.testing.as_mut() else {
            return;
        };
        match event {
            Event::Line(TestLine::Matched) => t.matched = true,
            Event::Line(TestLine::Prompt(text) | TestLine::Fail(text)) if !text.is_empty() => t.last = Some(text),
            Event::Line(_) => {}
            Event::Ended { timed_out, why } => {
                let said = if t.matched {
                    Some("Matched".to_string())
                } else {
                    t.last.take()
                };
                let fallback = if timed_out {
                    format!("No finger matched in {TEST_SECONDS} s")
                } else {
                    "Ended without a match".to_string()
                };
                self.result = Some(said.or(why.filter(|w| !w.is_empty())).unwrap_or(fallback));
                self.testing = None;
            }
        }
    }

    /// The section's rows: the lock bind's keys with Change, Lock now with
    /// Preview, and the fingerprint test while fingerprint unlock is on.
    pub fn rows<'a>(&'a self, bind: Option<&'a Bind>, loaded: bool, fingerprint: bool) -> Vec<Element<'a, Msg>> {
        let mut rows = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        let (detail, mut controls) = match bind {
            Some(b) => (
                "Change it on Keyboard › Key binds".to_string(),
                vec![shortcuts::keycaps(&b.combo)],
            ),
            None if loaded => ("No key bind runs lock-screen.sh".to_string(), Vec::new()),
            None => ("Loading…".to_string(), Vec::new()),
        };
        controls.push(ui::action("Change", bind.map(|_| Msg::ChangeShortcut), Action::Normal));
        rows.push(ui::item(ico::KEYBOARD, "Lock the screen".into(), detail, controls));
        rows.push(ui::item(
            ico::LOCK,
            "Lock now".into(),
            "Preview shows the lock screen in a window, nothing locked".into(),
            vec![ui::button_group(vec![
                ("Preview", Some(Msg::Preview), Action::Normal),
                ("Lock now", Some(Msg::LockNow), Action::Primary),
            ])],
        ));
        if fingerprint {
            rows.push(ui::item(
                ico::FINGERPRINT_PATTERN,
                "Test fingerprint".into(),
                self.test_detail(),
                vec![ui::action(
                    "Test",
                    self.testing.is_none().then_some(Msg::TestFingerprint),
                    Action::Normal,
                )],
            ));
        }
        rows
    }

    /// The test row's line: what the reader says while it runs, then how
    /// it ended.
    fn test_detail(&self) -> String {
        match (&self.testing, &self.result) {
            (Some(t), _) => t.last.clone().unwrap_or_else(|| "Touch the reader…".into()),
            (None, Some(result)) => result.clone(),
            (None, None) => format!("Touch the reader within {TEST_SECONDS} s; nothing unlocks"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_test_lines() {
        assert_eq!(
            parse_line(r#"Prompt("Touch the reader")"#),
            Some(TestLine::Prompt("Touch the reader".into()))
        );
        assert_eq!(parse_line(r#"Prompt("")"#), Some(TestLine::Prompt(String::new())));
        assert_eq!(
            parse_line(r#"Fail("Not a match, try again…")"#),
            Some(TestLine::Fail("Not a match, try again…".into()))
        );
        assert_eq!(
            parse_line(r#"Fail("say \"hi\"")"#),
            Some(TestLine::Fail("say \"hi\"".into()))
        );
        assert_eq!(parse_line("Matched"), Some(TestLine::Matched));
        assert_eq!(parse_line("  Matched  "), Some(TestLine::Matched));
        assert_eq!(parse_line("fprint: VerifyStarted(Ok(()))"), None);
        assert_eq!(parse_line(""), None);
    }

    fn running() -> State {
        State {
            testing: Some(Testing::default()),
            ..State::default()
        }
    }

    #[test]
    fn shows_what_the_reader_says_then_the_match() {
        let mut s = running();
        assert_eq!(s.test_detail(), "Touch the reader…");
        s.progress(Event::Line(TestLine::Prompt("Place your finger".into())));
        assert_eq!(s.test_detail(), "Place your finger");
        // An empty prompt hides the line on the lock screen: keep the last.
        s.progress(Event::Line(TestLine::Prompt(String::new())));
        assert_eq!(s.test_detail(), "Place your finger");
        s.progress(Event::Line(TestLine::Fail("No match".into())));
        assert_eq!(s.test_detail(), "No match");
        s.progress(Event::Line(TestLine::Matched));
        s.progress(Event::Ended {
            timed_out: false,
            why: None,
        });
        assert!(s.testing.is_none());
        assert_eq!(s.test_detail(), "Matched");
    }

    #[test]
    fn a_test_without_a_match_shows_the_last_word() {
        let mut s = running();
        s.progress(Event::Line(TestLine::Fail("No match".into())));
        s.progress(Event::Ended {
            timed_out: true,
            why: None,
        });
        assert_eq!(s.test_detail(), "No match");
        // Nothing said before the time ran out.
        let mut s = running();
        s.progress(Event::Ended {
            timed_out: true,
            why: None,
        });
        assert_eq!(s.test_detail(), "No finger matched in 20 s");
        // It could not test: why, from its log.
        let mut s = running();
        s.progress(Event::Ended {
            timed_out: false,
            why: Some("stopped: no reader".into()),
        });
        assert_eq!(s.test_detail(), "stopped: no reader");
    }
}
