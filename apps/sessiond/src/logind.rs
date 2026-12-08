//! The session's lock and sleep, as hypridle's `lock_cmd`, `before_sleep_cmd` and `after_sleep_cmd` did them, and
//! logind's idle inhibitors (`systemd-inhibit --what=idle`), which hold the idle steps off as hypridle honoured them.

use std::path::Path;
use std::process::Stdio;

use tokio::process::Command;
use tokio::sync::watch;
use zbus::Connection;
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

use crate::idle::{self, Commands};
use crate::stream::next_item;

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn block_inhibited(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.User",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1/user/self"
)]
trait User {
    /// The user's graphical session: its id and object path.
    #[zbus(property)]
    fn display(&self) -> zbus::Result<(String, OwnedObjectPath)>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Session",
    default_service = "org.freedesktop.login1"
)]
trait Session {
    #[zbus(signal)]
    fn lock(&self) -> zbus::Result<()>;
}

/// `before_sleep_cmd`: the lock is asked for before the machine sleeps.
const BEFORE_SLEEP: Commands = &[&["loginctl", "lock-session"]];
/// `after_sleep_cmd`: the screen back on with its brightness, and the sound server started again.
const AFTER_SLEEP: Commands = &[
    &["hyprctl", "dispatch", "hl.dsp.dpms(\"on\")"],
    &["brightnessctl", "-r"],
    &["systemctl", "--user", "restart", "wireplumber"],
];

fn failed(what: &str) -> impl Fn(zbus::Error) -> String + '_ {
    move |error| format!("{what}: {error}")
}

/// Whether logind's blocking inhibitors include idle (`BlockInhibited` is a `:`-separated list).
pub fn blocks_idle(block_inhibited: &str) -> bool {
    block_inhibited.split(':').any(|what| what == "idle")
}

/// Sends whether a logind idle inhibitor is held, on each change.
pub async fn watch_inhibitors(system: &Connection, inhibited: &watch::Sender<bool>) -> Result<(), String> {
    let failed = failed("logind inhibitors");
    let manager = ManagerProxy::new(system).await.map_err(&failed)?;
    let mut changes = manager.receive_block_inhibited_changed().await;
    inhibited.send_replace(blocks_idle(&manager.block_inhibited().await.map_err(&failed)?));
    while let Some(change) = next_item(&mut changes).await {
        inhibited.send_replace(blocks_idle(&change.get().await.map_err(&failed)?));
    }
    Err("logind inhibitors: the bus stopped sending changes".to_owned())
}

/// `lock_cmd`: each `loginctl lock-session` (Super+L, the lock step, the lid, before sleep) runs lock-screen.sh, which
/// keeps one lock at a time.
pub async fn watch_lock(system: &Connection, config_dir: &Path) -> Result<(), String> {
    let failed = failed("session lock");
    let (_, path) = UserProxy::new(system)
        .await
        .map_err(&failed)?
        .display()
        .await
        .map_err(&failed)?;
    let session = SessionProxy::builder(system)
        .path(path)
        .map_err(&failed)?
        .build()
        .await
        .map_err(&failed)?;
    let mut locks = session.receive_lock().await.map_err(&failed)?;
    let script = config_dir.join("scripts/lock-screen.sh");
    while next_item(&mut locks).await.is_some() {
        println!("dots-sessiond: lock asked for, starting lock-screen.sh");
        match Command::new("bash").arg(&script).stdin(Stdio::null()).spawn() {
            Ok(mut child) => {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
            }
            Err(error) => eprintln!("dots-sessiond: cannot start lock-screen.sh: {error}"),
        }
    }
    Err("session lock: the bus stopped sending locks".to_owned())
}

/// Holds a delay inhibitor, so logind waits for the lock before the machine sleeps, and wakes the screen after.
pub async fn watch_sleep(system: &Connection) -> Result<(), String> {
    let failed = failed("sleep");
    let manager = ManagerProxy::new(system).await.map_err(&failed)?;
    let mut sleeps = manager.receive_prepare_for_sleep().await.map_err(&failed)?;
    let take = || manager.inhibit("sleep", "dots-sessiond", "Lock the session before sleep", "delay");
    let mut delay = Some(take().await.map_err(&failed)?);
    while let Some(signal) = next_item(&mut sleeps).await {
        let start = signal.args().map_err(&failed)?.start;
        if start {
            println!("dots-sessiond: going to sleep, locking first");
            idle::run(BEFORE_SLEEP).await;
            // Dropping the descriptor lets logind go on.
            delay = None;
        } else {
            println!("dots-sessiond: woke up");
            idle::run(AFTER_SLEEP).await;
            if delay.is_none() {
                delay = Some(take().await.map_err(&failed)?);
            }
        }
    }
    drop(delay);
    Err("sleep: the bus stopped sending sleep signals".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_in_the_block_list_holds() {
        assert!(blocks_idle("idle"));
        assert!(blocks_idle("sleep:idle:handle-lid-switch"));
        assert!(!blocks_idle(""));
        assert!(!blocks_idle("sleep:handle-idle-action"));
    }
}
