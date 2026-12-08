//! What the flyout can ask for: Wi-Fi on and off, scanning, joining and leaving networks, forgetting them, and
//! switching VPNs and Tailscale (one at a time: a VPN coming up turns the others off). Every command ends in
//! one `Result` event.
//!
//! A command is done when NetworkManager has taken the request, not when the connection is up: the flyout
//! watches the state for that, and NetworkManager asks the secret agent for a password while it is activating.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::networks::{Ap, SavedWifi, build_networks, is_hidden};
use crate::nm::{Active, DEVICE_WIFI, ManagerProxy, Nm, Saved, SettingsConnectionProxy, SettingsProxy, WirelessProxy};
use crate::protocol::{Command, Event, Tailscale};
use crate::tailscale;

/// The connections a join created, by SSID, until they have connected. The secret agent deletes one when the
/// user gives up on its password, so a network with a wrong password is not left saved.
pub type Joins = Arc<Mutex<HashMap<String, OwnedObjectPath>>>;

/// The settings of a new connection as `AddAndActivateConnection` takes them.
type NewConnection = HashMap<&'static str, HashMap<&'static str, Value<'static>>>;

const NOT_FOR_NETWORKMANAGER: &str = "this command is not for NetworkManager";

/// Why a command failed: something NetworkManager said, or something this program found out itself.
enum Failure {
    Bus(zbus::Error),
    Said(String),
}

impl From<zbus::Error> for Failure {
    fn from(error: zbus::Error) -> Self {
        Self::Bus(error)
    }
}

impl From<String> for Failure {
    fn from(text: String) -> Self {
        Self::Said(text)
    }
}

impl Failure {
    /// NetworkManager's own description when it gave one.
    fn text(self) -> String {
        match self {
            Self::Bus(zbus::Error::MethodError(_, Some(description), _)) => description,
            Self::Bus(error) => error.to_string(),
            Self::Said(text) => text,
        }
    }
}

/// The name of a command on the wire, which is also what its `Result` event calls it.
pub(crate) fn name(command: &Command) -> &'static str {
    match command {
        Command::Scan => "scan",
        Command::Wifi { .. } => "wifi",
        Command::Connect { .. } => "connect",
        Command::Activate { .. } => "activate",
        Command::Disconnect { .. } => "disconnect",
        Command::Forget { .. } => "forget",
        Command::Vpn { .. } => "vpn",
        Command::Tailscale { .. } => "tailscale",
        Command::Secret { .. } => "secret",
        Command::Cancel { .. } => "cancel",
        Command::Pause { .. } => "pause",
    }
}

/// Runs one command. `pending` gets the connection a join creates.
pub async fn run(nm: &Nm, command: Command, pending: &Joins) -> Event {
    let cmd = name(&command).to_owned();
    let outcome = match command {
        Command::Scan => scan(nm).await,
        Command::Wifi { on } => set_wifi(nm, on).await,
        Command::Connect { ssid, password } => connect(nm, &ssid, password.as_deref(), pending).await,
        Command::Activate { uuid } => activate(nm, &uuid).await,
        Command::Vpn { uuid, on: true } => switch_vpn_on(nm, &uuid).await,
        Command::Disconnect { uuid } | Command::Vpn { uuid, on: false } => deactivate(nm, &uuid).await,
        Command::Forget { uuid } => forget(nm, &uuid).await,
        Command::Tailscale { on } => switch_tailscale(nm, on).await,
        Command::Secret { .. } | Command::Cancel { .. } | Command::Pause { .. } => {
            Err(NOT_FOR_NETWORKMANAGER.to_owned().into())
        }
    };
    let error = outcome.err().map(Failure::text);
    Event::Result {
        cmd,
        ok: error.is_none(),
        error,
    }
}

async fn manager(nm: &Nm) -> zbus::Result<ManagerProxy<'static>> {
    ManagerProxy::builder(&nm.conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn settings(nm: &Nm) -> zbus::Result<SettingsProxy<'static>> {
    SettingsProxy::builder(&nm.conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// The saved connection with this UUID.
async fn saved_connection(nm: &Nm, uuid: &str) -> zbus::Result<OwnedObjectPath> {
    settings(nm).await?.get_connection_by_uuid(uuid).await
}

/// Asks every Wi-Fi device to scan. NetworkManager refuses a scan that comes too soon after the last one, which
/// does not matter: the list it has is fresh enough.
async fn scan(nm: &Nm) -> Result<(), Failure> {
    for device in nm.devices().await?.iter().filter(|device| device.kind == DEVICE_WIFI) {
        let Ok(builder) = WirelessProxy::builder(&nm.conn).path(device.path.as_ref()) else {
            continue;
        };
        if let Ok(wireless) = builder.cache_properties(CacheProperties::No).build().await {
            let _ = wireless.request_scan(HashMap::new()).await;
        }
    }
    Ok(())
}

async fn set_wifi(nm: &Nm, on: bool) -> Result<(), Failure> {
    Ok(manager(nm).await?.set_wireless_enabled(on).await?)
}

/// The access point to join for this SSID as the flyout lists it: the strongest one, hidden ones never.
fn find_ap<'a>(aps: &'a [Ap], ssid: &str) -> Result<&'a Ap, String> {
    aps.iter()
        .filter(|ap| !is_hidden(&ap.ssid) && String::from_utf8_lossy(&ap.ssid) == ssid)
        .reduce(|best, ap| if ap.strength > best.strength { ap } else { best })
        .ok_or_else(|| format!("{ssid} is out of range"))
}

/// The key management bits of an access point's `RsnFlags` and `WpaFlags`.
const KEY_MGMT_PSK: u32 = 0x100;
const KEY_MGMT_SAE: u32 = 0x400;

/// The key management a new connection to an access point uses: `sae` when its RSN flags offer SAE and not PSK
/// (WPA3 only), else `wpa-psk`. An access point in transition mode offers both and gets `wpa-psk`, which every
/// card can do. SAE exists only in RSN, so the WPA flags cannot change the answer.
fn key_mgmt(rsn_flags: u32, _wpa_flags: u32) -> &'static str {
    if rsn_flags & KEY_MGMT_SAE != 0 && rsn_flags & KEY_MGMT_PSK == 0 {
        "sae"
    } else {
        "wpa-psk"
    }
}

/// Whether the bar can set up a new connection to this access point: an open one, or one that takes a password
/// (WPA-PSK or WPA3). The rest (802.1X logins, OWE, Suite B, and WEP, which announces no key management at all)
/// need a connection the bar cannot make, so a join would only fail.
fn check_joinable(ap: &Ap, ssid: &str) -> Result<(), String> {
    let takes_a_password = (ap.rsn_flags | ap.wpa_flags) & (KEY_MGMT_PSK | KEY_MGMT_SAE) != 0;
    if ap.secured && !takes_a_password {
        return Err(format!(
            "{ssid} uses a login the bar cannot set up: use Network settings"
        ));
    }
    Ok(())
}

/// A new connection to this access point. A secured one gets its key management always, and the password when
/// there is one: without it NetworkManager asks the secret agent for the password while it activates.
fn new_connection(ap: &Ap, ssid: &str, password: Option<&str>) -> NewConnection {
    let mut settings = NewConnection::new();
    settings.insert(
        "connection",
        HashMap::from([
            ("id", Value::from(ssid.to_owned())),
            ("type", Value::from("802-11-wireless")),
        ]),
    );
    settings.insert(
        "802-11-wireless",
        HashMap::from([("ssid", Value::from(ap.ssid.clone()))]),
    );
    if ap.secured {
        let mut security = HashMap::from([("key-mgmt", Value::from(key_mgmt(ap.rsn_flags, ap.wpa_flags)))]);
        if let Some(password) = password {
            security.insert("psk", Value::from(password.to_owned()));
        }
        settings.insert("802-11-wireless-security", security);
    }
    settings
}

/// Joins a network: a saved one is activated as it is (a password sent with it is not used), a new one is
/// created and activated, and remembered in `pending`. A saved network the bar could not set up is still joined,
/// since its connection already exists.
async fn connect(nm: &Nm, ssid: &str, password: Option<&str>, pending: &Joins) -> Result<(), Failure> {
    let devices = nm.devices().await?;
    let aps = nm.wifi_access_points(&devices).await.aps;
    let ap = find_ap(&aps, ssid)?;
    let manager = manager(nm).await?;

    let saved: Vec<SavedWifi> = nm
        .saved_connections()
        .await?
        .into_iter()
        .filter_map(|saved| match saved {
            Saved::Wifi(wifi) => Some(wifi),
            Saved::Vpn(_) => None,
        })
        .collect();
    // The row the flyout drew for this SSID names the saved connection to use, whichever of several it is.
    let uuid = build_networks(std::slice::from_ref(ap), &saved, None, None)
        .into_iter()
        .find_map(|network| network.saved);

    if let Some(uuid) = uuid {
        let connection = saved_connection(nm, &uuid).await?;
        manager.activate_connection(&connection, &ap.device, &ap.path).await?;
        return Ok(());
    }
    check_joinable(ap, ssid)?;
    let (connection, _activation) = manager
        .add_and_activate_connection(new_connection(ap, ssid, password), &ap.device, &ap.path)
        .await?;
    pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(ssid.to_owned(), connection);
    Ok(())
}

/// Activates a saved connection on whichever device and network NetworkManager finds for it.
async fn activate(nm: &Nm, uuid: &str) -> Result<(), Failure> {
    let connection = saved_connection(nm, uuid).await?;
    let anywhere = OwnedObjectPath::default();
    manager(nm)
        .await?
        .activate_connection(&connection, &anywhere, &anywhere)
        .await?;
    Ok(())
}

/// Takes the connection with this UUID down. One that is not up is already as asked.
async fn deactivate(nm: &Nm, uuid: &str) -> Result<(), Failure> {
    let manager = manager(nm).await?;
    for active in nm
        .active_connections()
        .await?
        .iter()
        .filter(|active| active.uuid == uuid)
    {
        take_down(&manager, active).await?;
    }
    Ok(())
}

async fn forget(nm: &Nm, uuid: &str) -> Result<(), Failure> {
    let connection = saved_connection(nm, uuid).await?;
    let stored = SettingsConnectionProxy::builder(&nm.conn)
        .path(connection.as_ref())?
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    Ok(stored.delete().await?)
}

/// The active connections NetworkManager runs a VPN for. Tailscale is not among them, and neither is
/// NetworkManager's own Tailscale plugin connection: both are Tailscale's daemon's to run, so taking the plugin
/// connection down would run its own `tailscale down` right after our `tailscale up`.
fn network_manager_vpns(active: &[Active]) -> impl Iterator<Item = &Active> {
    active
        .iter()
        .filter(|active| matches!(active.kind.as_str(), "vpn" | "wireguard") && !active.tailscale_plugin)
}

/// The NetworkManager VPNs to take down before the one with this UUID comes up: the other ones.
fn others_to_take_down<'a>(active: &'a [Active], target: &'a str) -> impl Iterator<Item = &'a Active> {
    network_manager_vpns(active).filter(move |active| active.uuid != target)
}

/// Whether Tailscale goes down before a NetworkManager VPN comes up: when it is running.
fn tailscale_goes_down(tailscale: &Tailscale) -> bool {
    tailscale.running
}

/// NetworkManager's answer to taking down a connection that is not up.
const NOT_ACTIVE: &str = "org.freedesktop.NetworkManager.ConnectionNotActive";

fn is_not_active(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _) if name.as_str() == NOT_ACTIVE)
}

/// Takes an active connection down. One that went down in the meantime is as asked.
async fn take_down(manager: &ManagerProxy<'_>, active: &Active) -> Result<(), Failure> {
    match manager.deactivate_connection(&active.path).await {
        Err(error) if is_not_active(&error) => Ok(()),
        outcome => Ok(outcome?),
    }
}

/// One VPN at a time: before a VPN comes up, every other NetworkManager VPN and Tailscale go down. What would
/// not go down is returned as text and does not stop the one that comes up.
async fn take_other_vpns_down(nm: &Nm, uuid: &str) -> Result<Vec<String>, Failure> {
    let manager = manager(nm).await?;
    let active = nm.active_connections().await?;
    let mut problems = Vec::new();
    for other in others_to_take_down(&active, uuid) {
        if let Err(failure) = take_down(&manager, other).await {
            problems.push(format!("could not turn off {}: {}", other.name, failure.text()));
        }
    }
    if tailscale_goes_down(&tailscale::status().await)
        && let Err(error) = tailscale::set(false).await
    {
        problems.push(format!("could not turn off Tailscale: {error}"));
    }
    Ok(problems)
}

/// Brings a VPN up with the others down. An other that would not go down does not stop it: that and a failure to
/// bring it up are all in the error.
async fn switch_vpn_on(nm: &Nm, uuid: &str) -> Result<(), Failure> {
    let mut problems = take_other_vpns_down(nm, uuid)
        .await
        .unwrap_or_else(|failure| vec![failure.text()]);
    if let Err(failure) = activate(nm, uuid).await {
        problems.insert(0, failure.text());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; ").into())
    }
}

/// One VPN at a time: NetworkManager VPNs go down before `tailscale up`.
async fn switch_tailscale(nm: &Nm, on: bool) -> Result<(), Failure> {
    if on {
        let manager = manager(nm).await?;
        for vpn in network_manager_vpns(&nm.active_connections().await?) {
            take_down(&manager, vpn).await?;
        }
    }
    Ok(tailscale::set(on).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::parse_command;
    use serde_json::Value as Json;
    use zbus::message::Message;
    use zbus::names::OwnedErrorName;
    use zbus::zvariant::OwnedValue;

    fn ap(ssid: &[u8], strength: u8) -> Ap {
        Ap {
            ssid: ssid.to_vec(),
            strength,
            secured: true,
            ..Ap::default()
        }
    }

    fn active(kind: &str) -> Active {
        Active {
            path: OwnedObjectPath::default(),
            uuid: format!("u-{kind}"),
            name: format!("n-{kind}"),
            kind: kind.to_owned(),
            tailscale_plugin: false,
        }
    }

    fn vpn(uuid: &str, kind: &str) -> Active {
        Active {
            uuid: uuid.to_owned(),
            ..active(kind)
        }
    }

    fn method_error(name: &str) -> zbus::Error {
        let call = Message::method_call("/", "DeactivateConnection")
            .unwrap()
            .build(&())
            .unwrap();
        let reply = Message::error(&call.header(), name).unwrap().build(&()).unwrap();
        zbus::Error::MethodError(OwnedErrorName::try_from(name).unwrap(), None, reply)
    }

    #[test]
    fn connect_to_missing_ssid_reports_error() {
        let aps = [ap(b"Home", 60), ap(b"Cafe", 40)];
        assert_eq!(find_ap(&aps, "Gone").unwrap_err(), "Gone is out of range");
        assert_eq!(find_ap(&[], "Home").unwrap_err(), "Home is out of range");
        assert_eq!(
            find_ap(&aps, "home").unwrap_err(),
            "home is out of range",
            "names are case sensitive"
        );
        assert_eq!(find_ap(&aps, "Cafe").unwrap().ssid, b"Cafe");
    }

    #[test]
    fn the_strongest_access_point_of_a_name_is_joined() {
        let aps = [ap(b"Home", 40), ap(b"Home", 80), ap(b"Home", 60)];
        assert_eq!(find_ap(&aps, "Home").unwrap().strength, 80);
    }

    #[test]
    fn a_name_with_bytes_that_are_not_text_is_found_by_the_name_the_flyout_shows() {
        let aps = [ap(b"bad\xFF", 50)];
        assert_eq!(find_ap(&aps, "bad\u{FFFD}").unwrap().ssid, b"bad\xFF");
    }

    #[test]
    fn hidden_access_points_are_never_joined() {
        let aps = [ap(b"", 90), ap(&[0, 0, 0], 90)];
        assert!(find_ap(&aps, "").is_err());
        assert!(find_ap(&aps, "\0\0\0").is_err());
    }

    #[test]
    fn key_mgmt_from_flags() {
        assert_eq!(key_mgmt(0x400, 0), "sae");
        assert_eq!(key_mgmt(0x100, 0), "wpa-psk");
        assert_eq!(
            key_mgmt(0x500, 0),
            "wpa-psk",
            "WPA2 and WPA3 together: every card can do WPA2"
        );
        assert_eq!(key_mgmt(0, 0x100), "wpa-psk", "WPA only");
        assert_eq!(key_mgmt(0, 0), "wpa-psk");
    }

    fn secured_with(rsn_flags: u32, wpa_flags: u32) -> Ap {
        Ap {
            rsn_flags,
            wpa_flags,
            ..ap(b"Net", 50)
        }
    }

    #[test]
    fn networks_that_take_a_password_can_be_joined() {
        let open = Ap {
            secured: false,
            ..ap(b"Net", 50)
        };
        let joinable = [
            open,
            secured_with(0x108, 0),
            secured_with(0x408, 0),
            secured_with(0x508, 0),
            secured_with(0, 0x108),
            secured_with(0x208 | 0x100, 0),
        ];
        for access_point in joinable {
            assert_eq!(check_joinable(&access_point, "Net"), Ok(()), "flags: {access_point:?}");
        }
    }

    #[test]
    fn networks_that_need_another_login_are_refused() {
        let refused = [
            ("802.1X", secured_with(0x208, 0)),
            ("WPA 802.1X", secured_with(0, 0x208)),
            ("OWE", secured_with(0x808, 0)),
            ("OWE transition", secured_with(0x1008, 0)),
            ("Suite B", secured_with(0x2008, 0)),
            ("WEP", secured_with(0, 0)),
        ];
        for (kind, access_point) in refused {
            assert_eq!(
                check_joinable(&access_point, "Corp"),
                Err("Corp uses a login the bar cannot set up: use Network settings".to_owned()),
                "{kind}"
            );
        }
    }

    #[test]
    fn a_new_secured_connection_carries_ssid_key_management_and_password() {
        let mut access_point = ap(b"Home\xFF", 50);
        access_point.rsn_flags = 0x400;
        let settings = new_connection(&access_point, "Home\u{FFFD}", Some("hunter22"));
        assert_eq!(settings["connection"]["type"], Value::from("802-11-wireless"));
        assert_eq!(settings["connection"]["id"], Value::from("Home\u{FFFD}"));
        assert_eq!(settings["802-11-wireless"]["ssid"], Value::from(b"Home\xFF".to_vec()));
        let security = &settings["802-11-wireless-security"];
        assert_eq!(security["key-mgmt"], Value::from("sae"));
        assert_eq!(security["psk"], Value::from("hunter22"));
    }

    #[test]
    fn a_secured_connection_without_a_password_leaves_it_to_the_secret_agent() {
        let settings = new_connection(&ap(b"Home", 50), "Home", None);
        let security = &settings["802-11-wireless-security"];
        assert_eq!(security["key-mgmt"], Value::from("wpa-psk"));
        assert!(!security.contains_key("psk"));
    }

    #[test]
    fn an_open_connection_has_no_security_even_when_a_password_is_sent() {
        let open = Ap {
            secured: false,
            ..ap(b"Cafe", 50)
        };
        let settings = new_connection(&open, "Cafe", Some("hunter22"));
        assert!(!settings.contains_key("802-11-wireless-security"));
        assert_eq!(settings.len(), 2);
    }

    #[test]
    fn an_open_network_that_announces_wps_is_joined_as_open() {
        let announces_wps = HashMap::from([
            (
                "Ssid".to_owned(),
                OwnedValue::try_from(Value::from(b"Cafe".to_vec())).unwrap(),
            ),
            ("Flags".to_owned(), OwnedValue::try_from(Value::from(0x2u32)).unwrap()),
        ]);
        let access_point = crate::nm::access_point(&announces_wps).unwrap();
        assert_eq!(check_joinable(&access_point, "Cafe"), Ok(()));
        let settings = new_connection(&access_point, "Cafe", None);
        assert!(!settings.contains_key("802-11-wireless-security"));
    }

    #[test]
    fn tailscale_on_takes_only_networkmanager_vpns_down() {
        let active = ["802-11-wireless", "vpn", "wireguard", "tun", "loopback"].map(active);
        let kinds: Vec<&str> = network_manager_vpns(&active)
            .map(|active| active.kind.as_str())
            .collect();
        assert_eq!(kinds, ["vpn", "wireguard"]);
    }

    #[test]
    fn tailscale_on_leaves_networkmanagers_own_tailscale_connection_alone() {
        let plugin = Active {
            tailscale_plugin: true,
            ..active("vpn")
        };
        let active = [plugin, active("wireguard")];
        let uuids: Vec<&str> = network_manager_vpns(&active)
            .map(|active| active.uuid.as_str())
            .collect();
        assert_eq!(uuids, ["u-wireguard"]);
    }

    fn taken_down<'a>(active: &'a [Active], target: &'a str) -> Vec<&'a str> {
        others_to_take_down(active, target)
            .map(|active| active.uuid.as_str())
            .collect()
    }

    #[test]
    fn a_vpn_coming_up_takes_the_other_networkmanager_vpns_down() {
        let active = [
            vpn("wifi", "802-11-wireless"),
            vpn("proton", "wireguard"),
            vpn("work", "vpn"),
            vpn("new", "wireguard"),
            vpn("ts0", "tun"),
        ];
        assert_eq!(taken_down(&active, "new"), ["proton", "work"]);
    }

    #[test]
    fn a_vpn_coming_up_is_not_taken_down_itself() {
        let active = [vpn("new", "wireguard")];
        assert!(taken_down(&active, "new").is_empty());
        assert!(taken_down(&[], "new").is_empty());
    }

    #[test]
    fn a_vpn_coming_up_leaves_networkmanagers_own_tailscale_connection_alone() {
        let plugin = Active {
            tailscale_plugin: true,
            ..vpn("plugin", "vpn")
        };
        let active = [plugin, vpn("proton", "wireguard")];
        assert_eq!(taken_down(&active, "new"), ["proton"]);
    }

    fn tailscale_with(installed: bool, running: bool) -> Tailscale {
        Tailscale {
            installed,
            running,
            tailnet: String::new(),
        }
    }

    #[test]
    fn tailscale_goes_down_for_a_vpn_only_when_it_is_running() {
        assert!(tailscale_goes_down(&tailscale_with(true, true)));
        assert!(!tailscale_goes_down(&tailscale_with(true, false)));
        assert!(!tailscale_goes_down(&tailscale_with(false, false)));
    }

    #[test]
    fn a_connection_that_is_not_active_is_already_down() {
        assert!(is_not_active(&method_error(NOT_ACTIVE)));
    }

    #[test]
    fn other_errors_are_not_mistaken_for_a_connection_that_is_not_active() {
        assert!(!is_not_active(&method_error(
            "org.freedesktop.NetworkManager.PermissionDenied"
        )));
        assert!(!is_not_active(&zbus::Error::Failure(
            "The connection was not active.".to_owned()
        )));
    }

    #[test]
    fn results_are_named_after_their_command() {
        let lines = [
            r#"{"cmd":"scan"}"#,
            r#"{"cmd":"wifi","on":true}"#,
            r#"{"cmd":"connect","ssid":"Home"}"#,
            r#"{"cmd":"activate","uuid":"u"}"#,
            r#"{"cmd":"disconnect","uuid":"u"}"#,
            r#"{"cmd":"forget","uuid":"u"}"#,
            r#"{"cmd":"vpn","uuid":"u","on":false}"#,
            r#"{"cmd":"tailscale","on":true}"#,
            r#"{"cmd":"secret","id":1,"password":"p"}"#,
            r#"{"cmd":"cancel","id":1}"#,
            r#"{"cmd":"pause","on":true}"#,
        ];
        for line in lines {
            let tag = serde_json::from_str::<Json>(line).unwrap()["cmd"]
                .as_str()
                .unwrap()
                .to_owned();
            assert_eq!(name(&parse_command(line).unwrap()), tag, "line: {line}");
        }
    }
}
