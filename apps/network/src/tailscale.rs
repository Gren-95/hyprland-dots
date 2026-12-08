//! Tailscale through its command line: whether it is installed and up, and switching it on and off. The user is
//! Tailscale's operator, so none of this needs root.

use std::io::ErrorKind;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;
use tokio::time::timeout;

use crate::protocol::Tailscale;

/// A status that takes longer than this is given up, so one stuck call cannot hold up a snapshot.
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);

/// `tailscale up` waits for a login when the machine has none, so switching it is given up after this.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(30);

/// What `tailscale status --json` says, as the flyout shows it. Output that is not that JSON is a Tailscale that
/// is installed (something printed it) and not running.
pub fn parse_status(json: &str) -> Tailscale {
    let status: Value = serde_json::from_str(json).unwrap_or_default();
    Tailscale {
        installed: true,
        running: status["BackendState"] == "Running",
        tailnet: status["CurrentTailnet"]["Name"].as_str().unwrap_or_default().to_owned(),
    }
}

/// Why `tailscale up` cannot work from here: it would wait for a login in a browser.
const NEEDS_LOGIN: &str = "Tailscale needs a login: run tailscale up in a terminal";

/// Whether `tailscale status --json` says Tailscale waits for a login.
pub fn needs_login(json: &str) -> bool {
    serde_json::from_str::<Value>(json).unwrap_or_default()["BackendState"] == "NeedsLogin"
}

/// Runs `tailscale` with these arguments, ended after `limit`: its standard output, or what went wrong as text.
/// A program that is not there is `None`.
async fn tailscale(arguments: &[&str], limit: Duration) -> Option<Result<String, String>> {
    let mut command = Command::new("tailscale");
    command
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = match timeout(limit, command.output()).await {
        Err(_) => return Some(Err("tailscale did not answer in time".to_owned())),
        Ok(Err(error)) if error.kind() == ErrorKind::NotFound => return None,
        Ok(Err(error)) => return Some(Err(format!("could not run tailscale: {error}"))),
        Ok(Ok(output)) => output,
    };
    if output.status.success() {
        return Some(Ok(String::from_utf8_lossy(&output.stdout).into_owned()));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr.trim();
    Some(Err(if reason.is_empty() {
        format!("tailscale {}", output.status)
    } else {
        reason.to_owned()
    }))
}

/// The Tailscale of this machine, read now. Not installed is `installed: false`; `None` when it did not answer
/// (in time): a hiccup, or a daemon that is down.
pub async fn read() -> Option<Tailscale> {
    match tailscale(&["status", "--json", "--peers=false"], STATUS_TIMEOUT).await {
        None => Some(Tailscale::default()),
        Some(Ok(json)) => Some(parse_status(&json)),
        Some(Err(_)) => None,
    }
}

/// What the flyout shows for a Tailscale that is installed and does not answer: not running.
pub fn not_answering() -> Tailscale {
    Tailscale {
        installed: true,
        ..Tailscale::default()
    }
}

/// The Tailscale of this machine, read now. Not installed is `installed: false`; installed but not answering
/// (the daemon is down) is not running.
pub async fn status() -> Tailscale {
    read().await.unwrap_or_else(not_answering)
}

/// Whether Tailscale waits for a login now.
async fn waits_for_login() -> bool {
    let status = tailscale(&["status", "--json", "--peers=false"], STATUS_TIMEOUT).await;
    matches!(status, Some(Ok(json)) if needs_login(&json))
}

/// `tailscale up` or `tailscale down`. A Tailscale that waits for a login is not brought up: `up` would wait for
/// it until it is given up, and the flyout cannot show the login.
pub async fn set(on: bool) -> Result<(), String> {
    if on && waits_for_login().await {
        return Err(NEEDS_LOGIN.to_owned());
    }
    let action = if on { "up" } else { "down" };
    let outcome = tailscale(&[action], SWITCH_TIMEOUT)
        .await
        .unwrap_or_else(|| Err("tailscale is not installed".to_owned()))
        .map(drop);
    if on && outcome.is_err() && waits_for_login().await {
        return Err(NEEDS_LOGIN.to_owned());
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tailscale_state(installed: bool, running: bool, tailnet: &str) -> Tailscale {
        Tailscale {
            installed,
            running,
            tailnet: tailnet.to_owned(),
        }
    }

    #[test]
    fn parses_tailscale_status() {
        let running = r#"{"Version":"1.102.5","BackendState":"Running","CurrentTailnet":{"Name":"gren-95.github","MagicDNSEnabled":true}}"#;
        assert_eq!(parse_status(running), tailscale_state(true, true, "gren-95.github"));

        let stopped = r#"{"BackendState":"Stopped","CurrentTailnet":null}"#;
        assert_eq!(parse_status(stopped), tailscale_state(true, false, ""));

        let needs_login = r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/1"}"#;
        assert_eq!(parse_status(needs_login), tailscale_state(true, false, ""));
    }

    #[test]
    fn needs_login_from_status() {
        assert!(needs_login(
            r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/1"}"#
        ));
        for other in [
            r#"{"BackendState":"Running"}"#,
            r#"{"BackendState":"Stopped"}"#,
            r#"{"BackendState":"NeedsMachineAuth"}"#,
            "",
            "not json",
        ] {
            assert!(!needs_login(other), "{other:?}");
        }
    }

    #[test]
    fn unreadable_status_is_installed_and_not_running() {
        for garbage in ["", "not json", "[]", "null", r#"{"BackendState":["Running"]}"#] {
            assert_eq!(
                parse_status(garbage),
                tailscale_state(true, false, ""),
                "input: {garbage:?}"
            );
        }
    }
}
