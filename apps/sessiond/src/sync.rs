//! `dots-sessiond sync`: switches and schedules the background syncs, as `sync-toggle.sh` did. Immich runs from the
//! user's crontab, on the line after a `# QSSYNC:immich` marker, which is commented out while it is off; Jellyfin and
//! OneDrive run from Persistent systemd user timers, which are enabled or disabled.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::notify::{Notification, Notifier, Urgency};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Immich,
    Jellyfin,
    OneDrive,
}

pub const KINDS: [Kind; 3] = [Kind::Immich, Kind::Jellyfin, Kind::OneDrive];

impl Kind {
    pub fn parse(name: &str) -> Option<Self> {
        KINDS.into_iter().find(|kind| kind.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Immich => "immich",
            Kind::Jellyfin => "jellyfin",
            Kind::OneDrive => "onedrive",
        }
    }

    /// The user timer that runs it; `None` for the cron-run Immich sync.
    pub fn timer(self) -> Option<&'static str> {
        match self {
            Kind::Immich => None,
            Kind::Jellyfin => Some("jellyfin-sync.timer"),
            Kind::OneDrive => Some("onedrive-sync.timer"),
        }
    }
}

/// The crontab comment the Immich line follows.
const MARKER: &str = "# QSSYNC:immich";
/// When the Immich line is first added: hourly.
const IMMICH_SCHEDULE: &str = "0 * * * *";
/// How long the shell gets to refresh its sync indicators.
const SHELL_TIMEOUT: Duration = Duration::from_secs(2);

/// The command part of the Immich crontab line.
fn invocation(scripts_dir: &Path) -> String {
    format!("bash {}/immich-sync.sh", scripts_dir.display())
}

fn joined<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
    lines.into_iter().map(|line| format!("{line}\n")).collect()
}

/// The crontab with the marker and `line` (switched off) added; `None` when the marker is already there.
pub fn with_entry(text: &str, line: &str) -> Option<String> {
    if text.lines().any(|existing| existing == MARKER) {
        return None;
    }
    let current = text.trim_end_matches('\n');
    let before = if current.is_empty() {
        String::new()
    } else {
        format!("{current}\n")
    };
    Some(format!("{before}{MARKER}\n#{line}\n"))
}

/// The line after the marker, if any.
fn scheduled(text: &str) -> Option<&str> {
    text.lines().skip_while(|line| *line != MARKER).nth(1)
}

/// Whether the Immich line runs: it is not commented out (as in the script, a marker without a line counts as on).
pub fn cron_enabled(text: &str) -> bool {
    !scheduled(text).unwrap_or_default().starts_with('#')
}

/// `text` with the line after the marker given by `replace`.
fn after_marker(text: &str, replace: impl Fn(&str) -> String) -> String {
    let mut next = false;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let out = if next { replace(line) } else { line.to_owned() };
            next = line == MARKER;
            out
        })
        .collect();
    joined(lines.iter().map(String::as_str))
}

/// The crontab with the Immich line commented out or back in.
pub fn flipped(text: &str) -> String {
    after_marker(text, |line| match line.strip_prefix('#') {
        Some(rest) => rest.to_owned(),
        None => format!("#{line}"),
    })
}

/// The crontab with the Immich line on a new schedule, on or off as it was.
pub fn rescheduled(text: &str, schedule: &str, invocation: &str) -> String {
    let prefix = if cron_enabled(text) { "" } else { "#" };
    after_marker(text, |_| format!("{prefix}{schedule} {invocation}"))
}

/// A timer drop-in with a new `OnCalendar` schedule; the empty one clears the unit's own.
pub fn drop_in(schedule: &str) -> String {
    format!("[Timer]\nOnCalendar=\nOnCalendar={schedule}\n")
}

pub fn all_line(immich: bool, jellyfin: bool, onedrive: bool) -> String {
    let bit = |on: bool| u8::from(on);
    format!(
        "immich={} jellyfin={} onedrive={}",
        bit(immich),
        bit(jellyfin),
        bit(onedrive)
    )
}

/// Where the scripts and the user units are.
pub struct Paths {
    pub scripts_dir: PathBuf,
    pub units_dir: PathBuf,
}

impl Paths {
    pub fn of(home: &Path) -> Self {
        Self {
            scripts_dir: home.join(".config/scripts"),
            units_dir: home.join(".config/systemd/user"),
        }
    }
}

/// Runs a program quietly; whether it succeeded.
pub async fn quiet(program: &str, args: &[&str]) -> bool {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
    status.is_ok_and(|status| status.success())
}

async fn read_cron() -> String {
    let out = Command::new("crontab")
        .arg("-l")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;
    match out {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => String::new(),
    }
}

async fn write_cron(text: &str) -> Result<(), String> {
    let mut child = Command::new("crontab")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot run crontab: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .await
            .map_err(|error| format!("cannot write the crontab: {error}"))?;
    }
    let status = child.wait().await.map_err(|error| format!("crontab failed: {error}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "crontab refused the new table".to_owned())
}

fn have_cron() -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("crontab").is_file()))
}

/// Says why Immich cannot be switched without cron; not a failure of the command.
async fn cron_missing(kind: Kind) {
    eprintln!(
        "dots-sessiond sync: crontab is not installed, so {} sync cannot be scheduled",
        kind.name()
    );
    let notification = Notification {
        urgency: Urgency::Normal,
        key: "sync-toggle".into(),
        icon: "dialog-warning".to_owned(),
        title: "Sync unavailable".into(),
        body: format!("Install cronie to schedule {} sync.", kind.name()),
    };
    let Ok(session) = zbus::Connection::session().await else {
        return;
    };
    if let Ok(notifier) = Notifier::connect(&session).await {
        let _ = notifier.send(&notification).await;
    }
}

/// The crontab with the Immich entry present, written back when it had to be added.
async fn installed_cron(paths: &Paths) -> Result<String, String> {
    let text = read_cron().await;
    let line = format!("{IMMICH_SCHEDULE} {}", invocation(&paths.scripts_dir));
    match with_entry(&text, &line) {
        Some(added) => write_cron(&added).await.map(|()| added),
        None => Ok(text),
    }
}

/// Whether the sync of `kind` is on.
pub async fn status(kind: Kind, paths: &Paths) -> Result<bool, String> {
    match kind.timer() {
        Some(timer) => Ok(quiet("systemctl", &["--user", "is-enabled", timer]).await),
        None if !have_cron() => Ok(false),
        None => installed_cron(paths).await.map(|text| cron_enabled(&text)),
    }
}

/// Switches the sync of `kind` on or off.
pub async fn set(kind: Kind, on: bool, paths: &Paths) -> Result<(), String> {
    if let Some(timer) = kind.timer() {
        let verb = if on { "enable" } else { "disable" };
        quiet("systemctl", &["--user", verb, "--now", timer]).await;
        return Ok(());
    }
    if !have_cron() {
        cron_missing(kind).await;
        return Ok(());
    }
    let text = installed_cron(paths).await?;
    if cron_enabled(&text) == on {
        return Ok(());
    }
    write_cron(&flipped(&text)).await
}

async fn schedule(kind: Kind, expression: &str, paths: &Paths) -> Result<(), String> {
    if let Some(timer) = kind.timer() {
        // For a timer the expression is a systemd OnCalendar one ("daily", "*-*-* 04:00:00"), not a cron one.
        let dir = paths.units_dir.join(format!("{timer}.d"));
        std::fs::create_dir_all(&dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
        let file = dir.join("schedule.conf");
        std::fs::write(&file, drop_in(expression))
            .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
        quiet("systemctl", &["--user", "daemon-reload"]).await;
        return Ok(());
    }
    if !have_cron() {
        cron_missing(kind).await;
        return Ok(());
    }
    let text = installed_cron(paths).await?;
    write_cron(&rescheduled(&text, expression, &invocation(&paths.scripts_dir))).await
}

/// Asks the shell to read the sync state again (its status indicators).
pub async fn refresh_shell() {
    let ipc = quiet("qs", &["ipc", "call", "status", "refresh"]);
    let _ = tokio::time::timeout(SHELL_TIMEOUT, ipc).await;
}

pub const USAGE: &str = "usage: dots-sessiond sync {status {all|immich|jellyfin|onedrive} | toggle|enable|disable \
                         {immich|jellyfin|onedrive} | schedule {immich|jellyfin|onedrive} <schedule>}";

/// Why a sync command did not run.
pub enum Failure {
    Usage,
    Error(String),
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Failure::Error(error)
    }
}

/// `dots-sessiond sync <command> <kind> [schedule]`; prints what sync-toggle.sh printed.
pub async fn command(args: &[String], paths: &Paths) -> Result<(), Failure> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let kind = |name: &str| Kind::parse(name).ok_or(Failure::Usage);
    match words.as_slice() {
        ["status", "all"] => {
            let mut on = [false; 3];
            for (slot, kind) in on.iter_mut().zip(KINDS) {
                *slot = status(kind, paths).await?;
            }
            println!("{}", all_line(on[0], on[1], on[2]));
        }
        ["status", name] => println!("{}", u8::from(status(kind(name)?, paths).await?)),
        ["toggle", name] => {
            let kind = kind(name)?;
            let on = status(kind, paths).await?;
            set(kind, !on, paths).await?;
            refresh_shell().await;
            // The new state, so callers can react in one call.
            println!("{}", u8::from(status(kind, paths).await?));
        }
        [verb @ ("enable" | "disable"), name] => {
            set(kind(name)?, *verb == "enable", paths).await?;
            refresh_shell().await;
        }
        ["schedule", name, expression] if !expression.is_empty() => schedule(kind(name)?, expression, paths).await?,
        _ => return Err(Failure::Usage),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "0 * * * * bash /h/.config/scripts/immich-sync.sh";

    fn installed(enabled: bool) -> String {
        let prefix = if enabled { "" } else { "#" };
        format!("MAILTO=\"\"\n# QSSYNC:immich\n{prefix}{LINE}\n5 4 * * * other\n")
    }

    #[test]
    fn kinds_parse_and_have_their_backend() {
        assert_eq!(Kind::parse("immich"), Some(Kind::Immich));
        assert_eq!(Kind::parse("nope"), None);
        assert_eq!(Kind::Immich.timer(), None);
        assert_eq!(Kind::Jellyfin.timer(), Some("jellyfin-sync.timer"));
        assert_eq!(Kind::OneDrive.timer(), Some("onedrive-sync.timer"));
    }

    #[test]
    fn a_missing_entry_is_added_switched_off() {
        let text = with_entry("MAILTO=\"\"\n", LINE);
        assert_eq!(text, Some(format!("MAILTO=\"\"\n# QSSYNC:immich\n#{LINE}\n")));
        assert_eq!(with_entry("", LINE), Some(format!("# QSSYNC:immich\n#{LINE}\n")));
        assert_eq!(with_entry(&installed(true), LINE), None);
    }

    #[test]
    fn the_line_after_the_marker_says_whether_it_runs() {
        assert!(cron_enabled(&installed(true)));
        assert!(!cron_enabled(&installed(false)));
    }

    #[test]
    fn flipping_comments_only_that_line() {
        assert_eq!(flipped(&installed(true)), installed(false));
        assert_eq!(flipped(&installed(false)), installed(true));
    }

    #[test]
    fn a_new_schedule_keeps_on_or_off() {
        let inv = "bash /h/.config/scripts/immich-sync.sh";
        let off = rescheduled(&installed(false), "*/30 * * * *", inv);
        assert!(off.contains("\n#*/30 * * * * bash /h/.config/scripts/immich-sync.sh\n"));
        let on = rescheduled(&installed(true), "*/30 * * * *", inv);
        assert!(on.contains("\n*/30 * * * * bash /h/.config/scripts/immich-sync.sh\n"));
        assert!(on.ends_with("5 4 * * * other\n"));
    }

    #[test]
    fn a_timer_schedule_is_a_drop_in_that_clears_the_units_own() {
        assert_eq!(
            drop_in("*-*-* 04:00:00"),
            "[Timer]\nOnCalendar=\nOnCalendar=*-*-* 04:00:00\n"
        );
    }

    #[test]
    fn status_all_lists_every_kind() {
        assert_eq!(all_line(true, false, true), "immich=1 jellyfin=0 onedrive=1");
    }
}
