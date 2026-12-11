//! Thunderbolt devices that wait to be allowed, as `thunderbolt.sh watch` told about them: bolt (on the system bus)
//! allows what it allows on its own a moment after a plug; a device still only "connected" then gets a notification
//! whose Open settings button opens the settings app on the Thunderbolt devices.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, MatchRule, MessageStream};

use crate::notify::{Notification, Notifier, Urgency};
use crate::retry;
use crate::stream::next_item;

const BOLT: &str = "org.freedesktop.bolt";
const DEVICES: &str = "/org/freedesktop/bolt/devices";
const DEVICE_INTERFACE: &str = "org.freedesktop.bolt1.Device";
/// Where the kernel lists Thunderbolt domains (one per controller).
const SYSFS: &str = "/sys/bus/thunderbolt/devices";
/// How long after a plug bolt has allowed what it allows on its own.
const SETTLE: Duration = Duration::from_secs(2);

#[zbus::proxy(
    interface = "org.freedesktop.bolt1.Manager",
    default_service = "org.freedesktop.bolt",
    default_path = "/org/freedesktop/bolt"
)]
trait Manager {
    #[zbus(signal)]
    fn device_added(&self, device: OwnedObjectPath) -> zbus::Result<()>;
}

#[zbus::proxy(interface = "org.freedesktop.bolt1.Device", default_service = "org.freedesktop.bolt")]
trait Device {
    #[zbus(property)]
    fn status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn vendor(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn uid(&self) -> zbus::Result<String>;
}

/// A device in this state, a moment after it was plugged in, is not allowed and waits for the user.
pub fn waits_for_user(status: &str) -> bool {
    matches!(status, "connected" | "auth-error")
}

pub fn body(vendor: &str, name: &str) -> String {
    let device: Vec<&str> = [vendor, name].into_iter().filter(|part| !part.is_empty()).collect();
    format!("{} works once you allow it", device.join(" "))
}

/// Whether a device's changed `Status` means it was plugged in (a remembered device shows as a change to connected).
pub fn plugged(status: Option<&str>) -> bool {
    status == Some("connected")
}

pub fn has_controller(sysfs: &Path) -> bool {
    std::fs::read_dir(sysfs).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with("domain"))
    })
}

/// Whether bolt is installed: it runs, or the bus can start it.
async fn bolt_installed(system: &Connection) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(system).await else {
        return false;
    };
    let named = |names: Vec<zbus::names::OwnedBusName>| names.iter().any(|name| name.as_str() == BOLT);
    dbus.list_activatable_names().await.is_ok_and(named) || dbus.list_names().await.is_ok_and(named)
}

/// Waits a moment, then asks the user about the device if bolt left it waiting.
async fn check(system: Connection, notifier: Notifier, settings: PathBuf, path: OwnedObjectPath) {
    tokio::time::sleep(SETTLE).await;
    let device = async {
        let device = DeviceProxy::builder(&system)
            .path(path)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let status = device.status().await?;
        let vendor = device.vendor().await.unwrap_or_default();
        let name = device.name().await.unwrap_or_default();
        let uid = device.uid().await.unwrap_or_default();
        zbus::Result::Ok((status, vendor, name, uid))
    };
    let (status, vendor, name, uid) = match device.await {
        Ok(read) => read,
        Err(error) => return eprintln!("dots-sessiond: cannot read a Thunderbolt device from bolt: {error}"),
    };
    if !waits_for_user(&status) {
        return;
    }
    println!("dots-sessiond: Thunderbolt device {vendor} {name} waits to be allowed");
    let notification = Notification {
        urgency: Urgency::Normal,
        key: format!("thunderbolt-{uid}"),
        icon: "thunderbolt-symbolic".to_owned(),
        title: "Thunderbolt device not allowed".into(),
        body: body(&vendor, &name),
    };
    match notifier.ask(&notification, "open", "Open settings").await {
        Ok(true) => {
            // Its own process group, so it outlives a restart of this daemon; tokio reaps it.
            let started = tokio::process::Command::new(&settings)
                .args(["-p", "thunderbolt"])
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Err(error) = started {
                eprintln!("dots-sessiond: cannot open the settings app: {error}");
            }
        }
        Ok(false) => {}
        Err(error) => eprintln!("dots-sessiond: could not show the Thunderbolt notification: {error}"),
    }
}

/// The `Status` in a bolt device's `PropertiesChanged`, if it changed.
fn changed_status(message: &zbus::Message) -> Option<String> {
    let (interface, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
        message.body().deserialize().ok()?;
    if interface != DEVICE_INTERFACE {
        return None;
    }
    String::try_from(changed.get("Status")?.try_clone().ok()?).ok()
}

async fn follow(system: &Connection, notifier: &Notifier, settings: &Path) -> Result<(), String> {
    let failed = |error: zbus::Error| format!("Thunderbolt: {error}");
    let manager = ManagerProxy::new(system).await.map_err(failed)?;
    let mut added = manager.receive_device_added().await.map_err(failed)?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(BOLT)
        .and_then(|rule| rule.interface("org.freedesktop.DBus.Properties"))
        .and_then(|rule| rule.member("PropertiesChanged"))
        .and_then(|rule| rule.path_namespace(DEVICES))
        .map_err(failed)?
        .build();
    let mut changes = MessageStream::for_match_rule(rule, system, None)
        .await
        .map_err(failed)?;
    let start = |path: OwnedObjectPath| {
        tokio::spawn(check(system.clone(), notifier.clone(), settings.to_owned(), path));
    };
    loop {
        tokio::select! {
            signal = next_item(&mut added) => {
                let signal = signal.ok_or("Thunderbolt: bolt stopped sending added devices")?;
                start(signal.args().map_err(failed)?.device);
            }
            message = next_item(&mut changes) => {
                let message = message.ok_or("Thunderbolt: bolt stopped sending changes")?.map_err(failed)?;
                if plugged(changed_status(&message).as_deref())
                    && let Some(path) = message.header().path()
                {
                    start(path.to_owned().into());
                }
            }
        }
    }
}

/// Tells about devices that wait to be allowed, for ever. On a machine without a Thunderbolt controller or without
/// bolt it says so once and does nothing more.
pub async fn watch(system: &Connection, notifier: &Notifier, home: &Path) -> Result<(), String> {
    if !has_controller(Path::new(SYSFS)) || !bolt_installed(system).await {
        println!("dots-sessiond: no Thunderbolt controller or no bolt, not watching Thunderbolt devices");
        std::future::pending::<()>().await;
    }
    let settings = home.join(".local/bin/settings");
    retry::forever("Thunderbolt", retry::DELAY, || follow(system, notifier, &settings)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_and_failed_devices_wait_for_the_user() {
        assert!(waits_for_user("connected"));
        assert!(waits_for_user("auth-error"));
        assert!(!waits_for_user("authorized"));
        assert!(!waits_for_user("disconnected"));
    }

    #[test]
    fn the_body_names_the_device() {
        assert_eq!(
            body("Lenovo", "ThinkVision dock"),
            "Lenovo ThinkVision dock works once you allow it"
        );
        assert_eq!(body("", "Dock"), "Dock works once you allow it");
    }

    #[test]
    fn a_plug_is_a_change_of_status_to_connected() {
        assert!(plugged(Some("connected")));
        assert!(!plugged(Some("authorized")));
        assert!(!plugged(None));
    }

    #[test]
    fn a_machine_without_a_domain_has_no_controller() {
        let dir = std::env::temp_dir().join(format!("tb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!has_controller(&dir));
        std::fs::create_dir_all(dir.join("domain0")).unwrap();
        std::fs::create_dir_all(dir.join("0-0")).unwrap();
        assert!(has_controller(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
