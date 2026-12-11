//! `dots-sessiond hold <app> <reason>`: holds an `org.freedesktop.ScreenSaver` idle inhibitor for as long as it runs
//! (what lib/inhibit.sh's Python helper did). The hold belongs to this process's bus connection, so it ends when the
//! process ends however that happens. A provider that is not there yet (dots-sessiond starting) is tried again every
//! few seconds, and a provider that starts again (dots-sessiond restarted, its holds gone) gets the hold again.
//!
//! With `--with-parent` it also ends when the process that started it ends (idle-inhibit-hold.sh, which Quickshell
//! runs: a killed Quickshell must not leave idle held).

use std::os::unix::process::parent_id;
use std::time::Duration;

use tokio::signal::unix::{SignalKind, signal};
use zbus::Connection;

use crate::screensaver::NAME;
use crate::stream::next_item;

const PATH: &str = "/org/freedesktop/ScreenSaver";
/// How often a missing provider is tried again, and the parent looked at.
const AGAIN: Duration = Duration::from_secs(2);

pub const USAGE: &str = "usage: dots-sessiond hold [--with-parent] <app> <reason>";

async fn inhibit(session: &Connection, app: &str, reason: &str) -> bool {
    session
        .call_method(Some(NAME), PATH, Some(NAME), "Inhibit", &(app, reason))
        .await
        .is_ok()
}

pub async fn hold(app: &str, reason: &str, with_parent: bool) -> Result<(), String> {
    let failed = |error: zbus::Error| format!("hold: {error}");
    let session = Connection::session().await.map_err(failed)?;
    let dbus = zbus::fdo::DBusProxy::new(&session)
        .await
        .map_err(|error| failed(error.into()))?;
    let mut providers = dbus
        .receive_name_owner_changed_with_args(&[(0, NAME)])
        .await
        .map_err(|error| failed(error.into()))?;
    let mut terminate = signal(SignalKind::terminate()).map_err(|error| format!("hold: {error}"))?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|error| format!("hold: {error}"))?;
    let parent = parent_id();
    let mut held = inhibit(&session, app, reason).await;
    let mut again = tokio::time::interval(AGAIN);
    loop {
        tokio::select! {
            _ = terminate.recv() => return Ok(()),
            _ = interrupt.recv() => return Ok(()),
            change = next_item(&mut providers) => {
                let change = change.ok_or("hold: the bus stopped sending name changes")?;
                if change.args().is_ok_and(|args| args.new_owner().is_some()) {
                    held = inhibit(&session, app, reason).await;
                }
            }
            _ = again.tick() => {
                if with_parent && parent_id() != parent {
                    return Ok(());
                }
                if !held {
                    held = inhibit(&session, app, reason).await;
                }
            }
        }
    }
}
