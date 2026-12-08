//! `org.freedesktop.ScreenSaver`, which hypridle provided: a program asks it to keep the session awake with
//! `Inhibit`, and the hold ends with `UnInhibit` or when that program's bus connection closes. The shell's
//! idle-inhibit-hold.sh (media, fullscreen, Claude working, Stay Awake), game mode and browsers use it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::watch;
use zbus::Connection;
use zbus::fdo::{self, RequestNameFlags, RequestNameReply};
use zbus::message::Header;

use crate::stream::next_item;

pub const NAME: &str = "org.freedesktop.ScreenSaver";
/// hypridle answered on both; programs use either.
const PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];

#[derive(Debug)]
struct Hold {
    owner: String,
    app: String,
    reason: String,
}

/// The holds now in place, by cookie.
#[derive(Debug)]
pub struct Inhibitors {
    next: u32,
    held: HashMap<u32, Hold>,
}

impl Default for Inhibitors {
    fn default() -> Self {
        Self {
            next: 1,
            held: HashMap::new(),
        }
    }
}

impl Inhibitors {
    /// A new hold for the connection `owner`; the cookie is never 0 and never one in use.
    pub fn add(&mut self, owner: &str, app: &str, reason: &str) -> u32 {
        let mut cookie = self.next;
        while self.held.contains_key(&cookie) {
            cookie = cookie.checked_add(1).unwrap_or(1);
        }
        self.next = cookie.checked_add(1).unwrap_or(1);
        let hold = Hold {
            owner: owner.to_owned(),
            app: app.to_owned(),
            reason: reason.to_owned(),
        };
        self.held.insert(cookie, hold);
        cookie
    }

    /// Ends `owner`'s hold `cookie`; false when it has no such hold.
    pub fn remove(&mut self, owner: &str, cookie: u32) -> bool {
        let own = self.held.get(&cookie).is_some_and(|hold| hold.owner == owner);
        own && self.held.remove(&cookie).is_some()
    }

    /// Ends every hold of `owner`, whose connection closed; how many there were.
    pub fn drop_owner(&mut self, owner: &str) -> usize {
        let before = self.held.len();
        self.held.retain(|_, hold| hold.owner != owner);
        before - self.held.len()
    }

    pub fn count(&self) -> usize {
        self.held.len()
    }
}

struct Shared {
    held: Mutex<Inhibitors>,
    /// True while any hold is in place.
    inhibited: watch::Sender<bool>,
}

impl Shared {
    fn change<T>(&self, edit: impl FnOnce(&mut Inhibitors) -> T) -> T {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let result = edit(&mut held);
        self.inhibited.send_replace(held.count() > 0);
        result
    }
}

struct Service(Arc<Shared>);

fn sender(header: &Header<'_>) -> fdo::Result<String> {
    header
        .sender()
        .map(ToString::to_string)
        .ok_or_else(|| fdo::Error::Failed("the call has no sender".to_owned()))
}

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl Service {
    async fn inhibit(
        &self,
        #[zbus(header)] header: Header<'_>,
        application_name: String,
        reason_for_inhibit: String,
    ) -> fdo::Result<u32> {
        let owner = sender(&header)?;
        println!("dots-sessiond: idle held by {application_name:?}: {reason_for_inhibit:?}");
        Ok(self
            .0
            .change(|held| held.add(&owner, &application_name, &reason_for_inhibit)))
    }

    #[zbus(name = "UnInhibit")]
    async fn un_inhibit(&self, #[zbus(header)] header: Header<'_>, cookie: u32) -> fdo::Result<()> {
        let owner = sender(&header)?;
        self.0.change(|held| {
            if let Some(hold) = held.held.get(&cookie).filter(|hold| hold.owner == owner) {
                println!("dots-sessiond: idle released by {:?}: {:?}", hold.app, hold.reason);
            }
            held.remove(&owner, cookie);
        });
        Ok(())
    }
}

/// Provides the service on the session bus and drops the holds of programs that leave it. Ends with an error when the
/// name is taken (hypridle still running) or the bus stops sending.
pub async fn serve(session: &Connection, inhibited: watch::Sender<bool>) -> Result<(), String> {
    let failed = |error: zbus::Error| format!("ScreenSaver: {error}");
    let dbus = fdo::DBusProxy::new(session).await.map_err(failed)?;
    let mut owners = dbus.receive_name_owner_changed().await.map_err(failed)?;
    let shared = Arc::new(Shared {
        held: Mutex::new(Inhibitors::default()),
        inhibited,
    });
    shared.inhibited.send_replace(false);
    let objects = session.object_server();
    for path in PATHS {
        // A failed earlier run left its object: replace it, so the holds start empty with this one.
        let _ = objects.remove::<Service, _>(path).await;
        objects.at(path, Service(shared.clone())).await.map_err(failed)?;
    }
    let reply = session
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
        .map_err(failed)?;
    if reply == RequestNameReply::Exists {
        return Err(format!("{NAME} is taken by another program (hypridle still running?)"));
    }
    println!("dots-sessiond: providing {NAME}");
    while let Some(change) = next_item(&mut owners).await {
        let Ok(args) = change.args() else { continue };
        if args.new_owner().is_none() {
            let gone = args.name().to_string();
            let dropped = shared.change(|held| held.drop_owner(&gone));
            if dropped > 0 {
                println!("dots-sessiond: {dropped} idle hold(s) ended with their program");
            }
        }
    }
    Err("ScreenSaver: the bus stopped sending name changes".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_new_and_never_zero() {
        let mut held = Inhibitors::default();
        let a = held.add(":1.5", "app", "why");
        let b = held.add(":1.5", "app", "why");
        assert_ne!(a, 0);
        assert_ne!(a, b);
        assert_eq!(held.count(), 2);
    }

    #[test]
    fn uninhibit_releases_the_own_hold_only() {
        let mut held = Inhibitors::default();
        let cookie = held.add(":1.5", "app", "why");
        assert!(!held.remove(":1.9", cookie));
        assert!(held.remove(":1.5", cookie));
        assert!(!held.remove(":1.5", cookie));
        assert_eq!(held.count(), 0);
    }

    #[test]
    fn a_closed_connection_drops_all_its_holds() {
        let mut held = Inhibitors::default();
        held.add(":1.5", "a", "x");
        held.add(":1.5", "a", "y");
        held.add(":1.7", "b", "z");
        assert_eq!(held.drop_owner(":1.5"), 2);
        assert_eq!(held.count(), 1);
    }

    #[test]
    fn the_cookie_counter_skips_zero_when_it_wraps() {
        let mut held = Inhibitors {
            next: u32::MAX,
            ..Inhibitors::default()
        };
        assert_eq!(held.add(":1.5", "a", "x"), u32::MAX);
        assert_eq!(held.add(":1.5", "a", "x"), 1);
    }
}
