//! Reads NetworkManager over D-Bus and builds the [`State`] the flyout draws.
//!
//! Every read goes to the bus afresh: a snapshot is taken after a change, not kept up to date piece by piece.
//! A piece NetworkManager does not answer for is left at its default, so a snapshot always comes back.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use zbus::fdo::PropertiesProxy;
use zbus::names::InterfaceName;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, connection};

use crate::changes::{self, Changes};
use crate::networks::{Ap, SavedWifi, build_networks};
use crate::protocol::{State, Vpn, WifiState, Wired};
use crate::tailscale;

const SERVICE: &str = "org.freedesktop.NetworkManager";
const MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE_CONNECTION: &str = "org.freedesktop.NetworkManager.Connection.Active";

const TAILSCALE_PLUGIN: &str = "org.freedesktop.NetworkManager.tailscale";

const DEVICE_ETHERNET: u32 = 1;
pub(crate) const DEVICE_WIFI: u32 = 2;
const DEVICE_PREPARE: u32 = 40;
const DEVICE_NEED_AUTH: u32 = 60;
const DEVICE_SECONDARIES: u32 = 90;
const DEVICE_ACTIVATED: u32 = 100;
const DEVICE_FAILED: u32 = 120;
const ACTIVE_CONNECTION_ACTIVATED: u32 = 2;
/// `Flags` of an access point: it requires privacy (encryption).
const AP_FLAGS_PRIVACY: u32 = 0x1;

/// A call NetworkManager does not answer within this is given up, so one stuck piece cannot hold up a snapshot.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
pub(crate) trait Manager {
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn activate_connection(
        &self,
        connection: &OwnedObjectPath,
        device: &OwnedObjectPath,
        specific_object: &OwnedObjectPath,
    ) -> zbus::Result<OwnedObjectPath>;

    /// Returns the new connection and its activation.
    fn add_and_activate_connection(
        &self,
        connection: HashMap<&str, HashMap<&str, Value<'_>>>,
        device: &OwnedObjectPath,
        specific_object: &OwnedObjectPath,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;

    fn deactivate_connection(&self, active_connection: &OwnedObjectPath) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_wireless_enabled(&self, enabled: bool) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
pub(crate) trait Wireless {
    fn get_all_access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn request_scan(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/Settings"
)]
pub(crate) trait Settings {
    fn list_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;

    fn get_connection_by_uuid(&self, uuid: &str) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings.Connection",
    default_service = "org.freedesktop.NetworkManager"
)]
pub(crate) trait SettingsConnection {
    fn get_settings(&self) -> zbus::Result<ConnectionSettings>;

    fn delete(&self) -> zbus::Result<()>;
}

type Props = HashMap<String, OwnedValue>;
type ConnectionSettings = HashMap<String, Props>;

fn u32_of(props: &Props, key: &str) -> Option<u32> {
    props.get(key)?.downcast_ref::<u32>().ok()
}

fn u64_of(props: &Props, key: &str) -> Option<u64> {
    props.get(key)?.downcast_ref::<u64>().ok()
}

fn i64_of(props: &Props, key: &str) -> Option<i64> {
    props.get(key)?.downcast_ref::<i64>().ok()
}

fn u8_of(props: &Props, key: &str) -> Option<u8> {
    props.get(key)?.downcast_ref::<u8>().ok()
}

fn bool_of(props: &Props, key: &str) -> Option<bool> {
    props.get(key)?.downcast_ref::<bool>().ok()
}

fn string_of(props: &Props, key: &str) -> Option<String> {
    props.get(key)?.downcast_ref::<&str>().ok().map(str::to_owned)
}

fn bytes_of(props: &Props, key: &str) -> Option<Vec<u8>> {
    Vec::<u8>::try_from(props.get(key)?.try_clone().ok()?).ok()
}

fn path_of(props: &Props, key: &str) -> Option<OwnedObjectPath> {
    OwnedObjectPath::try_from(props.get(key)?.try_clone().ok()?).ok()
}

fn paths_of(props: &Props, key: &str) -> Vec<OwnedObjectPath> {
    props
        .get(key)
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Vec::<OwnedObjectPath>::try_from(value).ok())
        .unwrap_or_default()
}

/// The result of a read that may fail, or its default, with the failure on stderr.
fn or_default<T: Default>(what: &str, result: zbus::Result<T>) -> T {
    result.unwrap_or_else(|error| {
        eprintln!("dots-net: could not read {what} from NetworkManager: {error}");
        T::default()
    })
}

pub(crate) struct Device {
    pub path: OwnedObjectPath,
    pub kind: u32,
    pub state: u32,
    /// The connection that is up, coming up or going down on it.
    pub active_connection: Option<OwnedObjectPath>,
}

/// The Wi-Fi switch of the flyout: it needs a Wi-Fi device, and the radio is on only when asked for and there.
fn wifi_state(device_types: &[u32], enabled: bool) -> WifiState {
    let available = device_types.contains(&DEVICE_WIFI);
    WifiState {
        available,
        enabled: available && enabled,
        scanning: false,
    }
}

/// What the Wi-Fi devices do about a connection, as far as telling a join that is going on from one that is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WifiActivity {
    /// Nothing is coming up: disconnected, connected, or no Wi-Fi device.
    #[default]
    Idle,
    /// A connection is coming up: preparing, configuring, getting an address.
    Activating,
    /// A connection is coming up and waits for its password.
    NeedsPassword,
    /// The connection that was coming up failed.
    Failed,
}

fn wifi_activity(devices: &[Device]) -> WifiActivity {
    let states: Vec<u32> = devices
        .iter()
        .filter(|device| device.kind == DEVICE_WIFI)
        .map(|device| device.state)
        .collect();
    if states.contains(&DEVICE_NEED_AUTH) {
        WifiActivity::NeedsPassword
    } else if states
        .iter()
        .any(|state| (DEVICE_PREPARE..=DEVICE_SECONDARIES).contains(state))
    {
        WifiActivity::Activating
    } else if states.contains(&DEVICE_FAILED) {
        WifiActivity::Failed
    } else {
        WifiActivity::Idle
    }
}

fn wired_state(devices: &[Device]) -> Wired {
    let mut ethernet = devices.iter().filter(|device| device.kind == DEVICE_ETHERNET);
    Wired {
        available: ethernet.clone().next().is_some(),
        connected: ethernet.any(|device| device.state == DEVICE_ACTIVATED),
    }
}

/// Whether these settings are NetworkManager's Tailscale plugin connection, which Tailscale's own daemon runs.
fn is_tailscale_plugin(settings: &ConnectionSettings) -> bool {
    let service = settings.get("vpn").and_then(|vpn| string_of(vpn, "service-type"));
    service.as_deref() == Some(TAILSCALE_PLUGIN)
}

/// A saved connection the flyout lists.
#[derive(Debug, PartialEq)]
pub(crate) enum Saved {
    Wifi(SavedWifi),
    Vpn(Vpn),
}

/// Sorts a saved connection into what the flyout lists: Wi-Fi networks, `vpn` and `wireguard` connections.
/// NetworkManager's Tailscale plugin connection is a `vpn` too, but Tailscale has its own row.
fn classify(settings: &ConnectionSettings) -> Option<Saved> {
    let connection = settings.get("connection")?;
    let kind = string_of(connection, "type")?;
    let uuid = string_of(connection, "uuid")?;
    match kind.as_str() {
        "802-11-wireless" => Some(Saved::Wifi(SavedWifi {
            ssid: bytes_of(settings.get("802-11-wireless")?, "ssid")?,
            uuid,
            timestamp: u64_of(connection, "timestamp").unwrap_or_default(),
        })),
        "vpn" | "wireguard" => {
            if is_tailscale_plugin(settings) {
                return None;
            }
            Some(Saved::Vpn(Vpn {
                uuid,
                name: string_of(connection, "id")?,
                kind,
                active: false,
            }))
        }
        _ => None,
    }
}

/// An access point is secured when it asks for privacy (`Flags` bit 0, which WEP sets) or announces WPA or RSN
/// key management. The other `Flags` bits are WPS, which open networks announce too. Where it is (`path`,
/// `device`) is for the caller to fill in.
pub(crate) fn access_point(props: &Props) -> Option<Ap> {
    let [flags, wpa_flags, rsn_flags] =
        ["Flags", "WpaFlags", "RsnFlags"].map(|key| u32_of(props, key).unwrap_or_default());
    Some(Ap {
        ssid: bytes_of(props, "Ssid")?,
        strength: u8_of(props, "Strength").unwrap_or_default(),
        secured: flags & AP_FLAGS_PRIVACY != 0 || wpa_flags != 0 || rsn_flags != 0,
        rsn_flags,
        wpa_flags,
        ..Ap::default()
    })
}

/// The Wi-Fi devices as read now.
pub(crate) struct WifiReading {
    pub aps: Vec<Ap>,
    /// The SSID the device that is connected is connected to.
    pub active_ssid: Option<Vec<u8>>,
    /// The UUID of the connection that is up on it.
    pub active_uuid: Option<String>,
    /// The latest `LastScan` of the Wi-Fi devices: when a scan last finished, in ms of `CLOCK_BOOTTIME`; -1 for
    /// never, or no Wi-Fi device.
    pub last_scan: i64,
}

/// What NetworkManager has to say, read now: the state with `tailscale` left at its default, and what the state
/// does not carry: when the last scan finished and what the Wi-Fi devices are doing.
pub struct Reading {
    pub state: State,
    pub last_scan: i64,
    /// What the Wi-Fi devices do about a connection, which the state does not carry.
    pub wifi_activity: WifiActivity,
}

/// A connection that is up, coming up or going down.
pub(crate) struct Active {
    pub path: OwnedObjectPath,
    pub uuid: String,
    /// The name the connection was given.
    pub name: String,
    /// The type of the connection: `802-11-wireless`, `vpn`, `wireguard`, `tun`…
    pub kind: String,
    /// NetworkManager's Tailscale plugin connection: a `vpn` that Tailscale's own daemon runs.
    pub tailscale_plugin: bool,
}

pub struct Nm {
    pub(crate) conn: Connection,
}

pub async fn connect() -> zbus::Result<Nm> {
    let conn = connection::Builder::system()?
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await?;
    Ok(Nm { conn })
}

impl Nm {
    /// Everything the flyout draws, read now.
    pub async fn snapshot(&self) -> State {
        State {
            tailscale: tailscale::status().await,
            ..self.read_networkmanager().await.state
        }
    }

    /// What NetworkManager has to say for the flyout, read now; `tailscale` is left at its default, because asking
    /// Tailscale's command line takes longer than reading the bus.
    pub async fn read_networkmanager(&self) -> Reading {
        let manager = or_default("the manager", self.properties(MANAGER_PATH, SERVICE).await);
        let devices = or_default("the devices", self.devices().await);
        let device_types: Vec<u32> = devices.iter().map(|device| device.kind).collect();
        let wifi = wifi_state(&device_types, bool_of(&manager, "WirelessEnabled").unwrap_or(false));

        let WifiReading {
            aps,
            active_ssid,
            active_uuid,
            last_scan,
        } = self.wifi_access_points(&devices).await;
        let mut saved_wifi = Vec::new();
        let mut vpns = Vec::new();
        for saved in or_default("the saved connections", self.saved_connections().await) {
            match saved {
                Saved::Wifi(wifi) => saved_wifi.push(wifi),
                Saved::Vpn(vpn) => vpns.push(vpn),
            }
        }

        let active = self.activated_uuids(&paths_of(&manager, "ActiveConnections")).await;
        for vpn in &mut vpns {
            vpn.active = active.contains(&vpn.uuid);
        }
        vpns.sort_by(|a, b| (a.name.to_lowercase(), &a.name, &a.uuid).cmp(&(b.name.to_lowercase(), &b.name, &b.uuid)));

        let state = State {
            wifi,
            networks: build_networks(&aps, &saved_wifi, active_ssid.as_deref(), active_uuid.as_deref()),
            wired: wired_state(&devices),
            vpns,
            ..State::default()
        };
        Reading {
            state,
            last_scan,
            wifi_activity: wifi_activity(&devices),
        }
    }

    /// A notification each time something the snapshot reads has changed, folded together over 300 ms.
    pub async fn changes(&self) -> Changes {
        changes::watch(&self.conn).await
    }

    async fn properties(&self, path: &str, interface: &str) -> zbus::Result<Props> {
        let proxy = PropertiesProxy::builder(&self.conn)
            .destination(SERVICE)?
            .path(path)?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        Ok(proxy.get_all(InterfaceName::try_from(interface)?).await?)
    }

    pub(crate) async fn devices(&self) -> zbus::Result<Vec<Device>> {
        let manager = ManagerProxy::builder(&self.conn)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let mut devices = Vec::new();
        for path in manager.get_devices().await? {
            let Ok(props) = self.properties(path.as_str(), DEVICE).await else {
                continue;
            };
            devices.push(Device {
                kind: u32_of(&props, "DeviceType").unwrap_or_default(),
                state: u32_of(&props, "State").unwrap_or_default(),
                active_connection: path_of(&props, "ActiveConnection"),
                path,
            });
        }
        Ok(devices)
    }

    /// The access points of every Wi-Fi device, the SSID the device that is connected is connected to and the
    /// connection that is up on it, and when the last scan finished.
    pub(crate) async fn wifi_access_points(&self, devices: &[Device]) -> WifiReading {
        let mut aps = Vec::new();
        let mut active_ssid = None;
        let mut active_uuid = None;
        let mut last_scan = -1;
        for device in devices.iter().filter(|device| device.kind == DEVICE_WIFI) {
            let paths = or_default("the access points", self.access_point_paths(&device.path).await);
            let wireless = self
                .properties(device.path.as_str(), WIRELESS)
                .await
                .unwrap_or_default();
            last_scan = last_scan.max(i64_of(&wireless, "LastScan").unwrap_or(-1));
            let connected_to = if device.state == DEVICE_ACTIVATED {
                path_of(&wireless, "ActiveAccessPoint")
            } else {
                None
            };
            for path in paths {
                let Ok(props) = self.properties(path.as_str(), ACCESS_POINT).await else {
                    continue;
                };
                let Some(mut ap) = access_point(&props) else {
                    continue;
                };
                ap.path = path.clone();
                ap.device = device.path.clone();
                if connected_to.as_ref() == Some(&path) {
                    active_ssid = Some(ap.ssid.clone());
                    active_uuid = self.connection_uuid(device.active_connection.as_ref()).await;
                }
                aps.push(ap);
            }
        }
        WifiReading {
            aps,
            active_ssid,
            active_uuid,
            last_scan,
        }
    }

    /// The UUID of an active connection; none when it is gone or does not say.
    async fn connection_uuid(&self, active: Option<&OwnedObjectPath>) -> Option<String> {
        let props = self.properties(active?.as_str(), ACTIVE_CONNECTION).await.ok()?;
        string_of(&props, "Uuid")
    }

    async fn access_point_paths(&self, device: &OwnedObjectPath) -> zbus::Result<Vec<OwnedObjectPath>> {
        let wireless = WirelessProxy::builder(&self.conn)
            .path(device.as_ref())?
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        wireless.get_all_access_points().await
    }

    pub(crate) async fn saved_connections(&self) -> zbus::Result<Vec<Saved>> {
        let settings = SettingsProxy::builder(&self.conn)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        let mut saved = Vec::new();
        for path in settings.list_connections().await? {
            let Ok(builder) = SettingsConnectionProxy::builder(&self.conn).path(path.as_ref()) else {
                continue;
            };
            let Ok(connection) = builder.cache_properties(CacheProperties::No).build().await else {
                continue;
            };
            if let Some(entry) = connection.get_settings().await.ok().as_ref().and_then(classify) {
                saved.push(entry);
            }
        }
        Ok(saved)
    }

    /// Every active connection, in whatever state.
    pub(crate) async fn active_connections(&self) -> zbus::Result<Vec<Active>> {
        let manager = self.properties(MANAGER_PATH, SERVICE).await?;
        let mut active = Vec::new();
        for path in paths_of(&manager, "ActiveConnections") {
            let Ok(props) = self.properties(path.as_str(), ACTIVE_CONNECTION).await else {
                continue;
            };
            let (Some(uuid), Some(name), Some(kind)) = (
                string_of(&props, "Uuid"),
                string_of(&props, "Id"),
                string_of(&props, "Type"),
            ) else {
                continue;
            };
            let tailscale_plugin = kind == "vpn" && self.runs_tailscale_plugin(&props).await;
            active.push(Active {
                path,
                uuid,
                name,
                kind,
                tailscale_plugin,
            });
        }
        Ok(active)
    }

    /// Whether an active connection was made from NetworkManager's Tailscale plugin connection. A connection whose
    /// settings cannot be read is not.
    async fn runs_tailscale_plugin(&self, active: &Props) -> bool {
        let Some(path) = path_of(active, "Connection") else {
            return false;
        };
        let Ok(builder) = SettingsConnectionProxy::builder(&self.conn).path(path.as_ref()) else {
            return false;
        };
        let Ok(connection) = builder.cache_properties(CacheProperties::No).build().await else {
            return false;
        };
        connection
            .get_settings()
            .await
            .is_ok_and(|settings| is_tailscale_plugin(&settings))
    }

    /// The UUIDs of the connections that are fully up.
    async fn activated_uuids(&self, active_connections: &[OwnedObjectPath]) -> HashSet<String> {
        let mut uuids = HashSet::new();
        for path in active_connections {
            let Ok(props) = self.properties(path.as_str(), ACTIVE_CONNECTION).await else {
                continue;
            };
            if u32_of(&props, "State") == Some(ACTIVE_CONNECTION_ACTIVATED) {
                uuids.extend(string_of(&props, "Uuid"));
            }
        }
        uuids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    fn value(value: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(value.into()).unwrap()
    }

    fn props(entries: Vec<(&str, OwnedValue)>) -> Props {
        entries
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect()
    }

    fn settings(sections: Vec<(&str, Vec<(&str, OwnedValue)>)>) -> ConnectionSettings {
        sections
            .into_iter()
            .map(|(name, entries)| (name.to_string(), props(entries)))
            .collect()
    }

    fn device(kind: u32, state: u32) -> Device {
        Device {
            path: OwnedObjectPath::try_from("/").unwrap(),
            kind,
            state,
            active_connection: None,
        }
    }

    #[test]
    fn no_wifi_device_is_unavailable() {
        assert_eq!(wifi_state(&[], true), WifiState::default());
        assert_eq!(wifi_state(&[1, 13, 14], true), WifiState::default());
    }

    #[test]
    fn a_wifi_device_with_the_radio_on_is_available_and_enabled() {
        let state = wifi_state(&[1, 2], true);
        assert_eq!((state.available, state.enabled), (true, true));
    }

    #[test]
    fn the_radio_off_keeps_the_device_available_so_it_can_be_switched_on() {
        let state = wifi_state(&[2], false);
        assert_eq!((state.available, state.enabled), (true, false));
    }

    #[test]
    fn the_wifi_devices_are_activating_while_a_connection_comes_up() {
        for state in [40, 50, 70, 80, 90] {
            assert_eq!(
                wifi_activity(&[device(2, state)]),
                WifiActivity::Activating,
                "state {state}"
            );
        }
        assert_eq!(wifi_activity(&[device(2, 60)]), WifiActivity::NeedsPassword);
        assert_eq!(wifi_activity(&[device(2, 120)]), WifiActivity::Failed);
        for state in [0, 10, 20, 30, 100, 110] {
            assert_eq!(wifi_activity(&[device(2, state)]), WifiActivity::Idle, "state {state}");
        }
    }

    #[test]
    fn only_wifi_devices_count_for_wifi_activity() {
        assert_eq!(wifi_activity(&[]), WifiActivity::Idle);
        assert_eq!(wifi_activity(&[device(1, 40), device(13, 120)]), WifiActivity::Idle);
        assert_eq!(
            wifi_activity(&[device(1, 40), device(2, 30)]),
            WifiActivity::Idle,
            "an Ethernet device coming up is not a join"
        );
    }

    #[test]
    fn waiting_for_a_password_and_activating_outrank_a_failure_on_another_device() {
        assert_eq!(
            wifi_activity(&[device(2, 120), device(2, 60)]),
            WifiActivity::NeedsPassword
        );
        assert_eq!(
            wifi_activity(&[device(2, 120), device(2, 70)]),
            WifiActivity::Activating
        );
        assert_eq!(wifi_activity(&[device(2, 30), device(2, 120)]), WifiActivity::Failed);
    }

    #[test]
    fn wired_follows_the_ethernet_devices() {
        assert_eq!(wired_state(&[]), Wired::default());
        assert_eq!(wired_state(&[device(2, 100)]), Wired::default());
        assert_eq!(
            wired_state(&[device(1, 30)]),
            Wired {
                available: true,
                connected: false
            }
        );
        assert_eq!(
            wired_state(&[device(2, 100), device(1, 100)]),
            Wired {
                available: true,
                connected: true
            }
        );
    }

    #[test]
    fn an_access_point_is_secured_by_privacy_or_key_management() {
        let open = props(vec![
            ("Ssid", value(b"Open".to_vec())),
            ("Strength", value(70u8)),
            ("Flags", value(0u32)),
            ("WpaFlags", value(0u32)),
            ("RsnFlags", value(0u32)),
        ]);
        let wep = props(vec![("Ssid", value(b"Wep".to_vec())), ("Flags", value(1u32))]);
        let wpa2 = props(vec![("Ssid", value(b"Wpa2".to_vec())), ("RsnFlags", value(0x108u32))]);
        assert_eq!(
            access_point(&open),
            Some(Ap {
                ssid: b"Open".to_vec(),
                strength: 70,
                secured: false,
                ..Ap::default()
            })
        );
        assert!(access_point(&wep).unwrap().secured);
        assert!(access_point(&wpa2).unwrap().secured);
    }

    #[test]
    fn wps_flags_do_not_make_an_open_access_point_secured() {
        // Flags: 0x1 is privacy (WEP or any encryption); 0x2, 0x4 and 0x8 are WPS (any, push button, PIN).
        for wps in [0x2u32, 0x4, 0x8, 0xE] {
            let open = props(vec![("Ssid", value(b"Wps".to_vec())), ("Flags", value(wps))]);
            assert!(!access_point(&open).unwrap().secured, "Flags {wps:#x}");
        }
        let wps_and_privacy = props(vec![("Ssid", value(b"Wps".to_vec())), ("Flags", value(0x3u32))]);
        assert!(access_point(&wps_and_privacy).unwrap().secured);
    }

    #[test]
    fn an_access_point_keeps_the_key_management_it_offers() {
        let wpa3 = props(vec![
            ("Ssid", value(b"Wpa3".to_vec())),
            ("WpaFlags", value(0x1u32)),
            ("RsnFlags", value(0x400u32)),
        ]);
        let ap = access_point(&wpa3).unwrap();
        assert_eq!((ap.wpa_flags, ap.rsn_flags), (0x1, 0x400));
    }

    #[test]
    fn an_access_point_without_a_name_is_dropped() {
        assert_eq!(access_point(&props(vec![("Strength", value(70u8))])), None);
    }

    #[test]
    fn wireguard_and_plain_vpns_are_listed() {
        let wireguard = settings(vec![(
            "connection",
            vec![
                ("type", value("wireguard")),
                ("id", value("Proton FI-33")),
                ("uuid", value("u-wg")),
            ],
        )]);
        let openvpn = settings(vec![
            (
                "connection",
                vec![("type", value("vpn")), ("id", value("Work")), ("uuid", value("u-vpn"))],
            ),
            (
                "vpn",
                vec![("service-type", value("org.freedesktop.NetworkManager.openvpn"))],
            ),
        ]);
        assert_eq!(
            classify(&wireguard),
            Some(Saved::Vpn(Vpn {
                uuid: "u-wg".into(),
                name: "Proton FI-33".into(),
                kind: "wireguard".into(),
                active: false
            }))
        );
        assert_eq!(
            classify(&openvpn),
            Some(Saved::Vpn(Vpn {
                uuid: "u-vpn".into(),
                name: "Work".into(),
                kind: "vpn".into(),
                active: false
            }))
        );
    }

    #[test]
    fn the_tailscale_plugin_is_not_a_vpn_row() {
        let tailscale = settings(vec![
            (
                "connection",
                vec![
                    ("type", value("vpn")),
                    ("id", value("Tailscale")),
                    ("uuid", value("u-ts")),
                ],
            ),
            ("vpn", vec![("service-type", value(TAILSCALE_PLUGIN))]),
        ]);
        assert_eq!(classify(&tailscale), None);
    }

    #[test]
    fn wifi_connections_keep_their_ssid_bytes() {
        let wifi = settings(vec![
            (
                "connection",
                vec![
                    ("type", value("802-11-wireless")),
                    ("id", value("Home")),
                    ("uuid", value("u-home")),
                ],
            ),
            ("802-11-wireless", vec![("ssid", value(b"Home\xFF".to_vec()))]),
        ]);
        assert_eq!(
            classify(&wifi),
            Some(Saved::Wifi(SavedWifi {
                ssid: b"Home\xFF".to_vec(),
                uuid: "u-home".into(),
                timestamp: 0,
            }))
        );
    }

    #[test]
    fn wifi_connections_keep_when_they_last_connected() {
        let wifi = settings(vec![
            (
                "connection",
                vec![
                    ("type", value("802-11-wireless")),
                    ("uuid", value("u-home")),
                    ("timestamp", value(1_700_000_000u64)),
                ],
            ),
            ("802-11-wireless", vec![("ssid", value(b"Home".to_vec()))]),
        ]);
        let Some(Saved::Wifi(saved)) = classify(&wifi) else {
            panic!("a Wi-Fi connection");
        };
        assert_eq!(saved.timestamp, 1_700_000_000);
    }

    #[test]
    fn the_tailscale_plugin_is_told_by_its_service_type() {
        let with_service = |service: &str| settings(vec![("vpn", vec![("service-type", value(service.to_owned()))])]);
        assert!(is_tailscale_plugin(&with_service(TAILSCALE_PLUGIN)));
        assert!(!is_tailscale_plugin(&with_service(
            "org.freedesktop.NetworkManager.openvpn"
        )));
        assert!(!is_tailscale_plugin(&settings(vec![(
            "connection",
            vec![("type", value("wireguard"))]
        )])));
    }

    #[test]
    fn other_connection_types_are_not_listed() {
        let wired = settings(vec![(
            "connection",
            vec![
                ("type", value("802-3-ethernet")),
                ("id", value("Wired")),
                ("uuid", value("u-eth")),
            ],
        )]);
        assert_eq!(classify(&wired), None);
    }
}
