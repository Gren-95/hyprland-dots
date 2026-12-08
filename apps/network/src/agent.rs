//! The NetworkManager secret agent. NetworkManager asks it for a password when a connection needs one it does not
//! have: a new network joined without one, or a saved one whose password stopped working. A Wi-Fi password is
//! asked of the user through a `secret` event and handed to NetworkManager, which saves it with the connection;
//! anything else (802.1X logins, VPN plugins, Tailscale's plugin) is refused at once, with a toast that sends the
//! user to Network settings.
//!
//! Passwords pass through here on their way to NetworkManager. They are never logged, and no type that holds one
//! has a `Debug` that prints it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};
use zbus::Connection;
use zbus::fdo::DBusProxy;
use zbus::message::Header;
use zbus::names::WellKnownName;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Str};

use crate::commands::Joins;
use crate::nm::SettingsConnectionProxy;
use crate::protocol::{Event, SecretKind};

/// NetworkManager's bus name. Only its owner may ask for or cancel secrets.
const NETWORKMANAGER: &str = "org.freedesktop.NetworkManager";
/// Where NetworkManager calls every secret agent, on the agent's own bus name.
const AGENT_PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";
/// The name this agent registers under; NetworkManager logs it.
pub const IDENTIFIER: &str = "dots.net";
/// `NM_SECRET_AGENT_CAPABILITY_NONE`: no VPN hints.
const CAPABILITIES: u32 = 0;

const WIFI: &str = "802-11-wireless";
const WIFI_SECURITY: &str = "802-11-wireless-security";

/// `GetSecrets` flags: whether the user may be asked, and whether the secrets NetworkManager has failed (a wrong
/// password) so new ones are wanted.
const ALLOW_INTERACTION: u32 = 0x1;
const REQUEST_NEW: u32 = 0x2;

/// How long a request may take in all, held while locked and shown, from the moment NetworkManager asks.
/// NetworkManager gives up on its own call after about 120 s, perhaps without cancelling it, so the agent ends the
/// request a little before that and the user hears why.
const REQUEST_DEADLINE: Duration = Duration::from_secs(110);
/// How often a request held while the screen is locked looks whether it still is.
const LOCK_POLL: Duration = Duration::from_secs(2);
/// The file dots-lock writes in `$XDG_RUNTIME_DIR` while it locks. It outlives a lock that ended badly, so the
/// running dots-lock is what counts.
const LOCK_MARKER: &str = "dots-lock.locked";
const LOCK_PROCESS: &str = "dots-lock";

/// A connection's settings as NetworkManager sends them, and secrets as it takes them: `a{sa{sv}}`.
type Settings = HashMap<String, HashMap<String, OwnedValue>>;

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AgentManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager/AgentManager"
)]
trait AgentManager {
    fn register_with_capabilities(&self, identifier: &str, capabilities: u32) -> zbus::Result<()>;

    fn unregister(&self) -> zbus::Result<()>;
}

/// The errors a secret agent answers NetworkManager with. Their texts are fixed: none carries a value from a
/// request.
#[derive(zbus::DBusError, Debug, PartialEq)]
#[zbus(prefix = "org.freedesktop.NetworkManager.SecretAgent")]
pub enum AgentError {
    /// Nothing to give: a login the bar cannot ask for, or a request that may not ask the user.
    NoSecrets(String),
    /// The user gave up, or did not answer the prompt in time.
    UserCanceled(String),
    /// NetworkManager took the request back, or the screen stayed locked until the deadline.
    AgentCanceled(String),
}

fn no_secrets() -> AgentError {
    AgentError::NoSecrets("the bar cannot ask for these secrets".to_owned())
}

fn user_canceled() -> AgentError {
    AgentError::UserCanceled("the password was not given".to_owned())
}

fn agent_canceled() -> AgentError {
    AgentError::AgentCanceled("NetworkManager cancelled the request".to_owned())
}

/// Whether a request for this setting of a connection of this type is for a Wi-Fi password, which the bar asks
/// for, or for something else, which it refuses. Every VPN is something else, NetworkManager's Tailscale plugin
/// included, whatever its service: the parameter is there for the callers that have it at hand.
pub fn classify(setting_name: &str, conn_type: &str, _vpn_service: &str) -> SecretKind {
    if setting_name == WIFI_SECURITY && conn_type == WIFI {
        SecretKind::Wifi
    } else {
        SecretKind::Other
    }
}

/// Whether NetworkManager asks again because the password it has did not work.
fn is_retry(flags: u32) -> bool {
    flags & REQUEST_NEW != 0
}

/// Whether the user may be asked. Without it (an automatic connect) only saved secrets count, and this agent
/// saves none.
fn may_ask(flags: u32) -> bool {
    flags & ALLOW_INTERACTION != 0
}

/// The key a Wi-Fi password goes under, by the connection's key management: `psk` for WPA and WPA3, the WEP key
/// in use for WEP. Other key management (802.1X, OWE) takes no password from the bar.
fn secret_key(key_mgmt: &str, wep_tx_keyidx: u32) -> Option<String> {
    match key_mgmt {
        "wpa-psk" | "sae" => Some("psk".to_owned()),
        "none" if wep_tx_keyidx <= 3 => Some(format!("wep-key{wep_tx_keyidx}")),
        _ => None,
    }
}

fn string_of(settings: &Settings, section: &str, key: &str) -> Option<String> {
    let value = settings.get(section)?.get(key)?;
    value.downcast_ref::<&str>().ok().map(str::to_owned)
}

fn u32_of(settings: &Settings, section: &str, key: &str) -> Option<u32> {
    settings.get(section)?.get(key)?.downcast_ref::<u32>().ok()
}

fn ssid_of(settings: &Settings) -> Option<String> {
    let value = settings.get(WIFI)?.get("ssid")?.try_clone().ok()?;
    let bytes = Vec::<u8>::try_from(value).ok()?;
    (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// What to do with a `GetSecrets` request.
#[derive(Debug, PartialEq)]
enum Decision {
    /// Ask the user for the Wi-Fi password of `ssid`, which goes under `key`.
    Ask { ssid: String, key: String, retry: bool },
    /// Refuse, and tell the user that `name` needs Network settings.
    Refuse { name: String },
    /// Refuse without a word: the user may not be asked.
    Quiet,
}

fn decide(connection: &Settings, setting_name: &str, flags: u32) -> Decision {
    if !may_ask(flags) {
        return Decision::Quiet;
    }
    let conn_type = string_of(connection, "connection", "type").unwrap_or_default();
    let vpn_service = string_of(connection, "vpn", "service-type").unwrap_or_default();
    let ssid = ssid_of(connection);
    if classify(setting_name, &conn_type, &vpn_service) == SecretKind::Wifi {
        let key_mgmt = string_of(connection, WIFI_SECURITY, "key-mgmt").unwrap_or_default();
        let wep_tx_keyidx = u32_of(connection, WIFI_SECURITY, "wep-tx-keyidx").unwrap_or_default();
        if let (Some(ssid), Some(key)) = (ssid.clone(), secret_key(&key_mgmt, wep_tx_keyidx)) {
            return Decision::Ask {
                ssid,
                key,
                retry: is_retry(flags),
            };
        }
    }
    let name = string_of(connection, "connection", "id")
        .or(ssid)
        .unwrap_or_else(|| "This connection".to_owned());
    Decision::Refuse { name }
}

fn refusal_toast(name: &str) -> Event {
    Event::Toast {
        text: format!("{name} needs a login the bar cannot ask for: use Network settings"),
        key: None,
    }
}

fn held_while_locked_toast(ssid: &str) -> Event {
    Event::Toast {
        text: format!("Wi-Fi {ssid} needs its password: open the network flyout"),
        key: None,
    }
}

/// The secrets NetworkManager gets back: the password under its key in the Wi-Fi security setting.
fn wifi_secrets(key: &str, password: String) -> Settings {
    let section = HashMap::from([(key.to_owned(), OwnedValue::from(Str::from(password)))]);
    HashMap::from([(WIFI_SECURITY.to_owned(), section)])
}

/// How a waiting request ends. No `Debug`: one carries a password.
enum Reply {
    Password(String),
    /// The user gave up.
    Cancel,
    /// NetworkManager took the request back.
    Withdrawn,
}

struct Waiting {
    connection: OwnedObjectPath,
    setting: String,
    reply: oneshot::Sender<Reply>,
}

/// The requests waiting for the user, by id. Ids are never reused.
struct Pending {
    next_id: u64,
    waiting: HashMap<u64, Waiting>,
}

impl Default for Pending {
    fn default() -> Self {
        Self {
            next_id: 1,
            waiting: HashMap::new(),
        }
    }
}

impl Pending {
    /// A new request for this setting of this connection: its id and where its reply arrives.
    fn insert(&mut self, connection: OwnedObjectPath, setting: String) -> (u64, oneshot::Receiver<Reply>) {
        let id = self.next_id;
        self.next_id += 1;
        let (reply, receiver) = oneshot::channel();
        self.waiting.insert(
            id,
            Waiting {
                connection,
                setting,
                reply,
            },
        );
        (id, receiver)
    }

    /// Ends the request with this id. False when there is none (it ended already) or nobody waits on it any more.
    fn resolve(&mut self, id: u64, reply: Reply) -> bool {
        self.waiting
            .remove(&id)
            .is_some_and(|waiting| waiting.reply.send(reply).is_ok())
    }

    /// Ends every request for this setting of this connection as taken back by NetworkManager. How many there
    /// were.
    fn withdraw(&mut self, connection: &ObjectPath<'_>, setting: &str) -> usize {
        let ids: Vec<u64> = self
            .waiting
            .iter()
            .filter(|(_, waiting)| waiting.connection.as_str() == connection.as_str() && waiting.setting == setting)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.resolve(*id, Reply::Withdrawn);
        }
        ids.len()
    }

    fn remove(&mut self, id: u64) {
        self.waiting.remove(&id);
    }
}

/// How long requests wait; shorter in tests.
struct Timing {
    deadline: Duration,
    lock_poll: Duration,
}

const TIMING: Timing = Timing {
    deadline: REQUEST_DEADLINE,
    lock_poll: LOCK_POLL,
};

/// What the agent's calls share with whoever answers them.
struct Shared {
    pending: Mutex<Pending>,
    /// The unique name that owned NetworkManager's bus name when last looked up.
    networkmanager: Mutex<Option<String>>,
    events: UnboundedSender<Event>,
    joins: Joins,
    timing: Timing,
}

impl Shared {
    fn pending(&self) -> MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends an event on. Nobody listening any more means the program is ending, so it is dropped.
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Asks the user for the Wi-Fi password of `ssid`, for this setting of this connection: the password, or the
    /// error to answer NetworkManager with. While the screen is locked the request is held back; if
    /// NetworkManager gives up on it then, or the deadline passes, a toast tells the user where to enter the
    /// password. The deadline counts from now, the hold included.
    async fn ask(
        &self,
        connection: OwnedObjectPath,
        setting: String,
        ssid: &str,
        retry: bool,
        locked: &impl AsyncFn() -> bool,
    ) -> Result<String, AgentError> {
        let deadline = Instant::now() + self.timing.deadline;
        let (id, mut reply) = self.pending().insert(connection, setting);
        let outcome = self.wait(id, ssid, retry, deadline, &mut reply, locked).await;
        self.pending().remove(id);
        outcome
    }

    async fn wait(
        &self,
        id: u64,
        ssid: &str,
        retry: bool,
        deadline: Instant,
        reply: &mut oneshot::Receiver<Reply>,
        locked: &impl AsyncFn() -> bool,
    ) -> Result<String, AgentError> {
        while locked().await {
            if Instant::now() >= deadline {
                self.emit(held_while_locked_toast(ssid));
                return Err(agent_canceled());
            }
            let next_look = deadline.min(Instant::now() + self.timing.lock_poll);
            if let Ok(early) = timeout_at(next_look, &mut *reply).await {
                if matches!(early, Ok(Reply::Withdrawn)) {
                    self.emit(held_while_locked_toast(ssid));
                }
                return outcome(early);
            }
        }
        self.emit(Event::Secret {
            id,
            name: ssid.to_owned(),
            kind: SecretKind::Wifi,
            retry,
        });
        let ended = timeout_at(deadline, reply).await;
        // Only the user's own answer closes the prompt by itself; any other end has to be told.
        if !matches!(ended, Ok(Ok(Reply::Password(_) | Reply::Cancel))) {
            self.emit(Event::SecretGone { id });
        }
        match ended {
            Ok(answered) => outcome(answered),
            Err(_) => Err(user_canceled()),
        }
    }

    /// Takes the connection a join made for `ssid` out of the joins, when it is this connection.
    fn take_join(&self, ssid: &str, connection: &ObjectPath<'_>) -> Option<OwnedObjectPath> {
        let mut joins = self.joins.lock().unwrap_or_else(PoisonError::into_inner);
        let made_by_join = joins.get(ssid).is_some_and(|path| path.as_str() == connection.as_str());
        if made_by_join { joins.remove(ssid) } else { None }
    }

    /// Takes every connection a join made, except the one for the network that is `connected`: the program is
    /// ending, and a join that did not connect is given up.
    fn take_unconnected(&self, connected: Option<&str>) -> Vec<OwnedObjectPath> {
        let mut joins = self.joins.lock().unwrap_or_else(PoisonError::into_inner);
        let (kept, taken): (HashMap<_, _>, HashMap<_, _>) =
            joins.drain().partition(|(ssid, _)| Some(ssid.as_str()) == connected);
        *joins = kept;
        taken.into_values().collect()
    }

    /// Keeps the connection a join made for `ssid`: it connected.
    fn joined(&self, ssid: &str) {
        self.joins.lock().unwrap_or_else(PoisonError::into_inner).remove(ssid);
    }
}

/// A reply as the password or the error NetworkManager gets. A reply that never comes (its sender dropped) is
/// taken back.
fn outcome(reply: Result<Reply, oneshot::error::RecvError>) -> Result<String, AgentError> {
    match reply {
        Ok(Reply::Password(password)) => Ok(password),
        Ok(Reply::Cancel) => Err(user_canceled()),
        Ok(Reply::Withdrawn) | Err(_) => Err(agent_canceled()),
    }
}

/// Whether a call came from `owner`, the current owner of NetworkManager's bus name. A call without a sender, or
/// with no owner known, did not.
fn sent_by(sender: Option<&str>, owner: Option<&str>) -> bool {
    sender.is_some() && sender == owner
}

/// Whether dots-lock has the screen locked: its marker is there and it runs.
async fn is_locked() -> bool {
    let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    if !PathBuf::from(runtime_dir).join(LOCK_MARKER).exists() {
        return false;
    }
    tokio::process::Command::new("pgrep")
        .args(["-x", LOCK_PROCESS])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status()
        .await
        .is_ok_and(|status| status.success())
}

/// Deletes a connection a join made, so that giving up on it (its password was not given, or the program ended
/// first) does not leave a saved network that never connected behind.
async fn delete_connection(conn: Connection, path: OwnedObjectPath) {
    let deleted = async {
        SettingsConnectionProxy::builder(&conn)
            .path(path.as_ref())?
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .delete()
            .await
    };
    if let Err(error) = deleted.await {
        eprintln!("dots-net: could not delete the connection {path} of a join that gave up: {error}");
    }
}

/// The secret agent. Clones share everything: the one served on the bus and the one `serve` answers through are
/// the same agent.
#[derive(Clone)]
pub struct Agent {
    shared: Arc<Shared>,
    conn: Connection,
}

impl Agent {
    /// Serves the agent on this connection (NetworkManager's) and registers it. Its events go to `events`; `joins`
    /// are the connections joins made, shared with the commands.
    pub async fn start(conn: &Connection, events: UnboundedSender<Event>, joins: Joins) -> zbus::Result<Self> {
        let agent = Self {
            shared: Arc::new(Shared {
                pending: Mutex::new(Pending::default()),
                networkmanager: Mutex::new(None),
                events,
                joins,
                timing: TIMING,
            }),
            conn: conn.clone(),
        };
        conn.object_server().at(AGENT_PATH, agent.clone()).await?;
        if let Err(error) = agent.register().await {
            let _ = conn.object_server().remove::<Self, _>(AGENT_PATH).await;
            return Err(error);
        }
        agent.look_up_networkmanager().await;
        Ok(agent)
    }

    /// Looks up who owns NetworkManager's bus name now, and keeps the answer. None when nobody does or the bus
    /// does not say.
    async fn look_up_networkmanager(&self) -> Option<String> {
        let owner = async {
            let bus = DBusProxy::new(&self.conn).await?;
            bus.get_name_owner(WellKnownName::from_static_str_unchecked(NETWORKMANAGER).into())
                .await
        };
        let owner = owner.await.ok().map(|name| name.to_string());
        *self
            .shared
            .networkmanager
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = owner.clone();
        owner
    }

    /// Whether a call came from NetworkManager. Another sender gets one fresh look-up, for a NetworkManager that
    /// restarted under a new name.
    async fn is_from_networkmanager(&self, header: &Header<'_>) -> bool {
        let Some(sender) = header.sender().map(|name| name.as_str()) else {
            return false;
        };
        let known = self
            .shared
            .networkmanager
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if sent_by(Some(sender), known.as_deref()) {
            return true;
        }
        let allowed = sent_by(Some(sender), self.look_up_networkmanager().await.as_deref());
        if !allowed {
            eprintln!("dots-net: ignored a secret agent call from {sender}, which is not NetworkManager");
        }
        allowed
    }

    /// Registers with NetworkManager. `start` does; again after NetworkManager restarts, which forgets its agents.
    pub async fn register(&self) -> zbus::Result<()> {
        AgentManagerProxy::new(&self.conn)
            .await?
            .register_with_capabilities(IDENTIFIER, CAPABILITIES)
            .await
    }

    /// Unregisters and leaves the bus. NetworkManager cancels whatever it was still asking.
    pub async fn stop(&self) -> zbus::Result<()> {
        let unregistered = match AgentManagerProxy::new(&self.conn).await {
            Ok(manager) => manager.unregister().await,
            Err(error) => Err(error),
        };
        self.conn.object_server().remove::<Self, _>(AGENT_PATH).await?;
        unregistered
    }

    /// The user's answer to the `secret` event with this id: the password, or `None` for giving up. False when that
    /// request is over already (answered, timed out, or taken back by NetworkManager).
    pub fn answer(&self, id: u64, password: Option<String>) -> bool {
        let reply = password.map_or(Reply::Cancel, Reply::Password);
        self.shared.pending().resolve(id, reply)
    }

    /// Deletes the connections joins made that never connected, all but the one for the network that is
    /// `connected`: the program is ending, so a join still waiting for its password or its connection is given up
    /// and, as when the user gives up, must not stay saved.
    pub async fn abandon_joins(&self, connected: Option<&str>) {
        for connection in self.shared.take_unconnected(connected) {
            delete_connection(self.conn.clone(), connection).await;
        }
    }

    /// Tells the agent that the Wi-Fi network `ssid` is connected, so the connection a join made for it is kept
    /// from now on. Call it whenever a Wi-Fi connection to `ssid` (the name the flyout shows) is activated.
    pub fn joined(&self, ssid: &str) {
        self.shared.joined(ssid);
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.SecretAgent")]
impl Agent {
    async fn get_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        connection: Settings,
        connection_path: OwnedObjectPath,
        setting_name: String,
        _hints: Vec<String>,
        flags: u32,
    ) -> Result<Settings, AgentError> {
        if !self.is_from_networkmanager(&header).await {
            return Err(no_secrets());
        }
        let (ssid, key, retry) = match decide(&connection, &setting_name, flags) {
            Decision::Ask { ssid, key, retry } => (ssid, key, retry),
            Decision::Refuse { name } => {
                self.shared.emit(refusal_toast(&name));
                return Err(no_secrets());
            }
            Decision::Quiet => return Err(no_secrets()),
        };
        let asked = self
            .shared
            .ask(connection_path.clone(), setting_name, &ssid, retry, &is_locked)
            .await;
        match asked {
            Ok(password) => Ok(wifi_secrets(&key, password)),
            Err(error) => {
                if let Some(made) = self.shared.take_join(&ssid, &connection_path) {
                    tokio::spawn(delete_connection(self.conn.clone(), made));
                }
                Err(error)
            }
        }
    }

    async fn cancel_get_secrets(
        &self,
        #[zbus(header)] header: Header<'_>,
        connection_path: OwnedObjectPath,
        setting_name: String,
    ) {
        if !self.is_from_networkmanager(&header).await {
            return;
        }
        self.shared.pending().withdraw(&connection_path, &setting_name);
    }

    /// Secrets are NetworkManager's to keep (system-owned connections), so there is nothing to save.
    async fn save_secrets(&self, _connection: Settings, _connection_path: OwnedObjectPath) {}

    async fn delete_secrets(&self, _connection: Settings, _connection_path: OwnedObjectPath) {}
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::mpsc::{self, UnboundedReceiver};
    use tokio::sync::oneshot::error::TryRecvError;
    use tokio::time::timeout;
    use zbus::DBusError;
    use zbus::zvariant::Value;

    use super::*;

    fn path(text: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(text).unwrap()
    }

    fn value(value: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(value.into()).unwrap()
    }

    fn settings(sections: Vec<(&str, Vec<(&str, OwnedValue)>)>) -> Settings {
        sections
            .into_iter()
            .map(|(name, entries)| {
                let entries = entries
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect();
                (name.to_owned(), entries)
            })
            .collect()
    }

    fn wifi_connection(ssid: &[u8], key_mgmt: &str) -> Settings {
        settings(vec![
            (
                "connection",
                vec![
                    ("type", value(WIFI)),
                    ("id", value("Home profile")),
                    ("uuid", value("u-1")),
                ],
            ),
            (WIFI, vec![("ssid", value(ssid.to_vec()))]),
            (WIFI_SECURITY, vec![("key-mgmt", value(key_mgmt.to_owned()))]),
        ])
    }

    fn vpn_connection(name: &str, service: &str) -> Settings {
        settings(vec![
            (
                "connection",
                vec![("type", value("vpn")), ("id", value(name.to_owned()))],
            ),
            ("vpn", vec![("service-type", value(service.to_owned()))]),
        ])
    }

    #[test]
    fn classifies_wifi_and_other() {
        assert_eq!(classify(WIFI_SECURITY, WIFI, ""), SecretKind::Wifi, "Wi-Fi psk");
        assert_eq!(
            classify("vpn", "vpn", "org.freedesktop.NetworkManager.openvpn"),
            SecretKind::Other,
            "OpenVPN"
        );
        assert_eq!(
            classify("vpn", "vpn", "org.freedesktop.NetworkManager.tailscale"),
            SecretKind::Other,
            "Tailscale plugin"
        );
        assert_eq!(classify("802-1x", WIFI, ""), SecretKind::Other, "Wi-Fi 802.1X");
        assert_eq!(
            classify("802-1x", "802-3-ethernet", ""),
            SecretKind::Other,
            "wired 802.1X"
        );
        assert_eq!(
            classify(WIFI_SECURITY, "vpn", ""),
            SecretKind::Other,
            "not a Wi-Fi connection"
        );
        assert_eq!(classify("wireguard", "wireguard", ""), SecretKind::Other, "WireGuard");
    }

    #[test]
    fn concurrent_requests_keep_their_ids() {
        let mut pending = Pending::default();
        let (first, mut first_reply) = pending.insert(path("/c/1"), WIFI_SECURITY.to_owned());
        let (second, mut second_reply) = pending.insert(path("/c/2"), WIFI_SECURITY.to_owned());
        assert_ne!(first, second);

        assert!(pending.resolve(second, Reply::Password("second password".to_owned())));
        assert!(matches!(second_reply.try_recv(), Ok(Reply::Password(p)) if p == "second password"));
        assert!(
            matches!(first_reply.try_recv(), Err(TryRecvError::Empty)),
            "id 1 is still waiting"
        );

        assert!(!pending.resolve(second, Reply::Cancel), "id 2 is over");
        assert!(pending.resolve(first, Reply::Cancel));
        assert!(matches!(first_reply.try_recv(), Ok(Reply::Cancel)));
    }

    #[test]
    fn ids_are_never_reused() {
        let mut pending = Pending::default();
        let (first, _reply) = pending.insert(path("/c/1"), WIFI_SECURITY.to_owned());
        pending.remove(first);
        let (second, _reply) = pending.insert(path("/c/1"), WIFI_SECURITY.to_owned());
        assert_ne!(first, second);
        assert!(!pending.resolve(first, Reply::Cancel));
    }

    #[test]
    fn an_answer_nobody_waits_for_any_more_is_not_delivered() {
        let mut pending = Pending::default();
        let (id, reply) = pending.insert(path("/c/1"), WIFI_SECURITY.to_owned());
        drop(reply);
        assert!(!pending.resolve(id, Reply::Password("late".to_owned())));
    }

    #[test]
    fn networkmanager_cancels_only_the_requests_of_that_connection_and_setting() {
        let mut pending = Pending::default();
        let (_, mut home) = pending.insert(path("/c/1"), WIFI_SECURITY.to_owned());
        let (_, mut other_setting) = pending.insert(path("/c/1"), "802-1x".to_owned());
        let (_, mut other_connection) = pending.insert(path("/c/2"), WIFI_SECURITY.to_owned());

        assert_eq!(
            pending.withdraw(&ObjectPath::try_from("/c/1").unwrap(), WIFI_SECURITY),
            1
        );
        assert!(matches!(home.try_recv(), Ok(Reply::Withdrawn)));
        assert!(matches!(other_setting.try_recv(), Err(TryRecvError::Empty)));
        assert!(matches!(other_connection.try_recv(), Err(TryRecvError::Empty)));
        assert_eq!(
            pending.withdraw(&ObjectPath::try_from("/c/9").unwrap(), WIFI_SECURITY),
            0
        );
    }

    #[test]
    fn retry_flag_from_nm_flags() {
        assert!(is_retry(0x3), "interaction allowed and new secrets wanted");
        assert!(!is_retry(0x1), "interaction allowed only");
        assert!(is_retry(0x2 | 0x4));
        assert!(!is_retry(0));
    }

    #[test]
    fn the_password_goes_under_the_key_its_security_uses() {
        assert_eq!(secret_key("wpa-psk", 0).as_deref(), Some("psk"));
        assert_eq!(secret_key("sae", 0).as_deref(), Some("psk"));
        assert_eq!(secret_key("none", 0).as_deref(), Some("wep-key0"), "WEP");
        assert_eq!(secret_key("none", 2).as_deref(), Some("wep-key2"));
        assert_eq!(secret_key("none", 4), None, "no such WEP key");
        for other in ["wpa-eap", "wpa-eap-suite-b-192", "ieee8021x", "owe", ""] {
            assert_eq!(secret_key(other, 0), None, "{other:?}");
        }
    }

    #[test]
    fn a_wifi_password_request_is_asked_for_by_ssid() {
        assert_eq!(
            decide(&wifi_connection(b"Home\xFF", "sae"), WIFI_SECURITY, 0x3),
            Decision::Ask {
                ssid: "Home\u{FFFD}".to_owned(),
                key: "psk".to_owned(),
                retry: true
            }
        );
        assert_eq!(
            decide(&wifi_connection(b"Home", "wpa-psk"), WIFI_SECURITY, 0x5),
            Decision::Ask {
                ssid: "Home".to_owned(),
                key: "psk".to_owned(),
                retry: false
            }
        );
    }

    #[test]
    fn other_requests_are_refused_by_connection_name() {
        let openvpn = vpn_connection("Work", "org.freedesktop.NetworkManager.openvpn");
        assert_eq!(
            decide(&openvpn, "vpn", 0x1),
            Decision::Refuse {
                name: "Work".to_owned()
            }
        );
        let tailscale = vpn_connection("Tailscale", "org.freedesktop.NetworkManager.tailscale");
        assert_eq!(
            decide(&tailscale, "vpn", 0x1),
            Decision::Refuse {
                name: "Tailscale".to_owned()
            }
        );
        assert_eq!(
            decide(&wifi_connection(b"Corp", "wpa-eap"), "802-1x", 0x1),
            Decision::Refuse {
                name: "Home profile".to_owned()
            }
        );
        assert_eq!(
            decide(&wifi_connection(b"Corp", "ieee8021x"), WIFI_SECURITY, 0x1),
            Decision::Refuse {
                name: "Home profile".to_owned()
            },
            "a Wi-Fi security request the bar has no key for"
        );
        assert_eq!(
            decide(&Settings::new(), "vpn", 0x1),
            Decision::Refuse {
                name: "This connection".to_owned()
            }
        );
    }

    #[test]
    fn a_request_that_may_not_ask_the_user_is_refused_quietly() {
        assert_eq!(
            decide(&wifi_connection(b"Home", "wpa-psk"), WIFI_SECURITY, 0),
            Decision::Quiet
        );
        assert_eq!(
            decide(&wifi_connection(b"Home", "wpa-psk"), WIFI_SECURITY, 0x2),
            Decision::Quiet
        );
        let openvpn = vpn_connection("Work", "org.freedesktop.NetworkManager.openvpn");
        assert_eq!(decide(&openvpn, "vpn", 0), Decision::Quiet);
    }

    #[test]
    fn the_toasts_read_as_the_spec_words_them() {
        assert_eq!(
            refusal_toast("Work"),
            Event::Toast {
                text: "Work needs a login the bar cannot ask for: use Network settings".to_owned(),
                key: None
            }
        );
        assert_eq!(
            held_while_locked_toast("Home"),
            Event::Toast {
                text: "Wi-Fi Home needs its password: open the network flyout".to_owned(),
                key: None
            }
        );
    }

    #[test]
    fn the_answer_is_the_password_under_its_key_in_wifi_security() {
        let secrets = wifi_secrets("psk", "hunter22".to_owned());
        assert_eq!(secrets.len(), 1);
        let security = &secrets[WIFI_SECURITY];
        assert_eq!(security.len(), 1);
        assert_eq!(security["psk"].downcast_ref::<&str>().unwrap(), "hunter22");
    }

    #[test]
    fn settings_travel_as_networkmanagers_connection_dictionary() {
        use zbus::zvariant::Type;
        assert_eq!(Settings::SIGNATURE.to_string(), "a{sa{sv}}");
    }

    #[test]
    fn errors_carry_networkmanagers_names_and_no_values() {
        assert_eq!(
            no_secrets().name().as_str(),
            "org.freedesktop.NetworkManager.SecretAgent.NoSecrets"
        );
        assert_eq!(
            user_canceled().name().as_str(),
            "org.freedesktop.NetworkManager.SecretAgent.UserCanceled"
        );
        assert_eq!(
            agent_canceled().name().as_str(),
            "org.freedesktop.NetworkManager.SecretAgent.AgentCanceled"
        );
    }

    fn new_shared(deadline: Duration) -> (Shared, UnboundedReceiver<Event>) {
        let (events, received) = mpsc::unbounded_channel();
        let shared = Shared {
            pending: Mutex::new(Pending::default()),
            networkmanager: Mutex::new(None),
            events,
            joins: Joins::default(),
            timing: Timing {
                deadline,
                lock_poll: Duration::from_millis(5),
            },
        };
        (shared, received)
    }

    async fn unlocked() -> bool {
        false
    }

    /// A request for the Wi-Fi password of "Home" on connection `/c/1`.
    async fn ask_home(shared: &Shared, locked: impl AsyncFn() -> bool) -> Result<String, AgentError> {
        shared
            .ask(path("/c/1"), WIFI_SECURITY.to_owned(), "Home", false, &locked)
            .await
    }

    async fn next_secret_id(received: &mut UnboundedReceiver<Event>) -> u64 {
        match received.recv().await {
            Some(Event::Secret { id, name, kind, retry }) => {
                assert_eq!((name.as_str(), kind, retry), ("Home", SecretKind::Wifi, false));
                id
            }
            other => panic!("expected a secret event, got {other:?}"),
        }
    }

    fn withdraw_home(shared: &Shared) -> usize {
        shared
            .pending()
            .withdraw(&ObjectPath::try_from("/c/1").unwrap(), WIFI_SECURITY)
    }

    #[tokio::test]
    async fn the_users_password_is_what_networkmanager_gets() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let user = async {
            let id = next_secret_id(&mut received).await;
            assert!(shared.pending().resolve(id, Reply::Password("hunter22".to_owned())));
        };
        let (asked, ()) = tokio::join!(ask_home(&shared, unlocked), user);
        assert_eq!(asked, Ok("hunter22".to_owned()));
        assert!(shared.pending().waiting.is_empty());
        assert!(received.try_recv().is_err(), "an answered request is not gone");
    }

    #[tokio::test]
    async fn giving_up_is_user_canceled() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let user = async {
            let id = next_secret_id(&mut received).await;
            assert!(shared.pending().resolve(id, Reply::Cancel));
        };
        let (asked, ()) = tokio::join!(ask_home(&shared, unlocked), user);
        assert_eq!(asked, Err(user_canceled()));
        assert!(received.try_recv().is_err(), "a request the user gave up is not gone");
    }

    #[tokio::test]
    async fn not_answering_in_time_is_user_canceled() {
        let (shared, mut received) = new_shared(Duration::from_millis(20));
        let asked = ask_home(&shared, unlocked).await;
        assert_eq!(asked, Err(user_canceled()));
        let id = next_secret_id(&mut received).await;
        assert!(
            !shared.pending().resolve(id, Reply::Password("late".to_owned())),
            "timed out"
        );
        assert!(shared.pending().waiting.is_empty());
    }

    #[tokio::test]
    async fn networkmanager_taking_a_shown_request_back_is_agent_canceled_without_a_toast() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let networkmanager = async {
            let id = next_secret_id(&mut received).await;
            assert_eq!(withdraw_home(&shared), 1);
            id
        };
        let (asked, id) = tokio::join!(ask_home(&shared, unlocked), networkmanager);
        assert_eq!(asked, Err(agent_canceled()));
        assert_eq!(
            received.try_recv().ok(),
            Some(Event::SecretGone { id }),
            "the prompt closes"
        );
        assert!(received.try_recv().is_err(), "no toast for a request the user saw");
    }

    #[tokio::test]
    async fn a_shown_request_not_answered_in_time_is_gone() {
        let (shared, mut received) = new_shared(Duration::from_millis(20));
        let asked = ask_home(&shared, unlocked).await;
        assert_eq!(asked, Err(user_canceled()));
        let id = next_secret_id(&mut received).await;
        assert_eq!(received.try_recv().ok(), Some(Event::SecretGone { id }));
        assert!(received.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_shown_request_whose_reply_can_never_come_is_gone() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let dropped = async {
            let id = next_secret_id(&mut received).await;
            shared.pending().remove(id);
            id
        };
        let (asked, id) = tokio::join!(ask_home(&shared, unlocked), dropped);
        assert_eq!(asked, Err(agent_canceled()));
        assert_eq!(received.try_recv().ok(), Some(Event::SecretGone { id }));
    }

    #[tokio::test]
    async fn a_request_waits_while_the_screen_is_locked_and_shows_after_unlock() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let checks = AtomicUsize::new(0);
        let locked_three_times = async || checks.fetch_add(1, Ordering::SeqCst) < 3;
        let user = async {
            let id = next_secret_id(&mut received).await;
            assert_eq!(
                checks.load(Ordering::SeqCst),
                4,
                "shown on the first check that found it unlocked"
            );
            assert!(shared.pending().resolve(id, Reply::Password("hunter22".to_owned())));
        };
        let (asked, ()) = tokio::join!(ask_home(&shared, locked_three_times), user);
        assert_eq!(asked, Ok("hunter22".to_owned()));
    }

    #[tokio::test]
    async fn networkmanager_cancelling_while_locked_leaves_a_toast_instead_of_a_prompt() {
        let (shared, mut received) = new_shared(Duration::from_secs(5));
        let networkmanager = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(withdraw_home(&shared), 1);
        };
        let (asked, ()) = tokio::join!(ask_home(&shared, async || true), networkmanager);
        assert_eq!(asked, Err(agent_canceled()));
        assert_eq!(received.try_recv().ok(), Some(held_while_locked_toast("Home")));
        assert!(received.try_recv().is_err(), "never a secret event");
    }

    #[tokio::test]
    async fn a_hold_past_the_deadline_ends_in_the_toast_and_never_a_prompt() {
        let (shared, mut received) = new_shared(Duration::from_millis(50));
        let asked = timeout(Duration::from_secs(2), ask_home(&shared, async || true)).await;
        assert_eq!(asked.expect("the hold ends at the deadline"), Err(agent_canceled()));
        assert_eq!(received.try_recv().ok(), Some(held_while_locked_toast("Home")));
        assert!(received.try_recv().is_err(), "never a secret event");
        assert!(shared.pending().waiting.is_empty());
    }

    #[tokio::test]
    async fn an_unlock_near_the_deadline_leaves_only_the_time_that_is_left() {
        let deadline = Duration::from_millis(300);
        let (shared, mut received) = new_shared(deadline);
        let started = std::time::Instant::now();
        let locked_until_near_the_deadline = async || started.elapsed() < Duration::from_millis(250);
        let asked = ask_home(&shared, locked_until_near_the_deadline).await;
        let took = started.elapsed();
        assert_eq!(asked, Err(user_canceled()), "shown, then not answered in time");
        next_secret_id(&mut received).await;
        assert!(took >= deadline, "waited for the deadline: {took:?}");
        assert!(
            took < Duration::from_millis(450),
            "the answer got only what was left: {took:?}"
        );
    }

    #[test]
    fn only_networkmanager_may_ask_or_cancel() {
        let owner = Some(":1.7");
        assert!(sent_by(Some(":1.7"), owner), "NetworkManager");
        assert!(!sent_by(Some(":1.12345"), owner), "another program");
        assert!(!sent_by(None, owner), "no sender");
        assert!(!sent_by(Some(":1.7"), None), "NetworkManager not running");
        assert!(!sent_by(None, None));
    }

    #[test]
    fn giving_up_takes_back_only_the_connection_the_join_made() {
        let (shared, _received) = new_shared(Duration::from_secs(5));
        shared.joins.lock().unwrap().insert("Home".to_owned(), path("/c/1"));
        let other = ObjectPath::try_from("/c/2").unwrap();
        let made = ObjectPath::try_from("/c/1").unwrap();
        assert_eq!(
            shared.take_join("Home", &other),
            None,
            "a saved connection of the same name"
        );
        assert_eq!(shared.take_join("Cafe", &made), None);
        assert_eq!(shared.take_join("Home", &made), Some(path("/c/1")));
        assert!(shared.joins.lock().unwrap().is_empty());
        assert_eq!(shared.take_join("Home", &made), None, "taken once");
    }

    #[test]
    fn joins_that_never_connected_are_taken_when_the_program_ends() {
        let (shared, _received) = new_shared(Duration::from_secs(5));
        for (ssid, connection) in [("Home", "/c/1"), ("Cafe", "/c/2"), ("Work", "/c/3")] {
            shared.joins.lock().unwrap().insert(ssid.to_owned(), path(connection));
        }
        let mut taken: Vec<String> = shared
            .take_unconnected(Some("Home"))
            .iter()
            .map(|connection| connection.to_string())
            .collect();
        taken.sort();
        assert_eq!(taken, ["/c/2", "/c/3"]);
        assert_eq!(shared.joins.lock().unwrap().len(), 1, "the connected one stays");
        assert_eq!(
            shared.take_unconnected(None),
            [path("/c/1")],
            "none connected: all of them go"
        );
        assert!(shared.take_unconnected(None).is_empty(), "taken once");
    }

    #[test]
    fn a_join_that_connected_is_kept() {
        let (shared, _received) = new_shared(Duration::from_secs(5));
        shared.joins.lock().unwrap().insert("Home".to_owned(), path("/c/1"));
        shared.joins.lock().unwrap().insert("Cafe".to_owned(), path("/c/2"));
        shared.joined("Home");
        assert_eq!(shared.take_join("Home", &ObjectPath::try_from("/c/1").unwrap()), None);
        assert_eq!(
            shared.take_join("Cafe", &ObjectPath::try_from("/c/2").unwrap()),
            Some(path("/c/2")),
            "other joins stay"
        );
    }
}
