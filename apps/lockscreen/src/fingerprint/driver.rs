//! Runs the fingerprint [`Machine`] against fprintd and logind on the system
//! bus, and the backlight in /sys. The UI only sees [`FpUpdate`]s.
//!
//! fprintd signals are only trusted from the bus name's current owner: a
//! unicast signal skips match rules, so anyone on the bus could otherwise
//! send `VerifyStatus("verify-match")` and unlock the session.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::Path;
use std::time::Duration;

use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, Stream, StreamExt};
use tokio::sync::Notify;
use tokio::time::{Instant, MissedTickBehavior};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, DBusError, MatchRule, Message, MessageStream, message};

use super::machine::{Effect, FpError, Input, Machine};
use crate::probe;

const FPRINT: &str = "net.reactivated.Fprint";
const DEVICE_INTERFACE: &str = "net.reactivated.Fprint.Device";
const SCREEN_POLL: Duration = Duration::from_secs(2);
/// A wedged reader must not freeze the driver: every fprintd call gives up
/// after this and counts as an error (retried in 30 s).
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an unlock waits for the driver to release the reader.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(300);

static STOP: Notify = Notify::const_new();
static STOPPED: Notify = Notify::const_new();

async fn bounded<T>(limit: Duration, call: impl Future<Output = Result<T, FpError>>) -> Result<T, FpError> {
    tokio::time::timeout(limit, call)
        .await
        .unwrap_or_else(|_| Err(FpError::Other("fprintd did not answer".into())))
}

/// Asks the driver to stop scanning and release the reader, and waits a
/// little for it. Called on unlock, so fprintd is free for sudo and the next
/// lock at once.
pub async fn shutdown() {
    STOP.notify_one();
    let _ = tokio::time::timeout(SHUTDOWN_WAIT, STOPPED.notified()).await;
}

#[derive(Debug, Clone)]
pub enum FpUpdate {
    /// The fingerprint line; "" hides it.
    Prompt(String),
    /// A failed attempt for the password field's fail text.
    Fail(String),
    Matched,
}

#[zbus::proxy(
    interface = "net.reactivated.Fprint.Manager",
    default_service = "net.reactivated.Fprint",
    default_path = "/net/reactivated/Fprint/Manager"
)]
trait Manager {
    fn get_default_device(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "net.reactivated.Fprint.Device",
    default_service = "net.reactivated.Fprint"
)]
trait Device {
    fn claim(&self, username: &str) -> zbus::Result<()>;
    fn release(&self) -> zbus::Result<()>;
    fn verify_start(&self, finger_name: &str) -> zbus::Result<()>;
    fn verify_stop(&self) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

/// Sorts a D-Bus error by name into what the machine cares about.
pub fn error_kind(name: &str, message: &str) -> FpError {
    match name {
        "net.reactivated.Fprint.Error.NoSuchDevice" | "org.freedesktop.DBus.Error.ServiceUnknown" => FpError::NoDevice,
        "net.reactivated.Fprint.Error.NoEnrolledPrints" => FpError::NoEnrolled,
        _ => FpError::Other(format!("{name}: {message}")),
    }
}

fn classify(error: &zbus::Error) -> FpError {
    match error {
        zbus::Error::MethodError(name, description, _) => {
            error_kind(name.as_str(), description.as_deref().unwrap_or(""))
        }
        zbus::Error::FDO(fdo) => error_kind(fdo.name().as_str(), fdo.description().unwrap_or("")),
        other => FpError::Other(other.to_string()),
    }
}

/// The fingerprint updates for the UI. Ends after a match.
pub fn updates() -> impl Stream<Item = FpUpdate> {
    iced::stream::channel(16, async move |mut output: Sender<FpUpdate>| {
        if let Err(error) = run(&mut output).await {
            eprintln!("fprint: stopped: {error}");
        }
    })
}

async fn send(output: &mut Sender<FpUpdate>, update: FpUpdate) {
    let _ = output.send(update).await;
}

async fn run(output: &mut Sender<FpUpdate>) -> zbus::Result<()> {
    let connection = Connection::system().await?;
    let login = LoginProxy::new(&connection).await?;
    let mut sleep_signals = login.receive_prepare_for_sleep().await?;
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(FPRINT)?
        .build();
    let mut fprint_signals = MessageStream::for_match_rule(rule, &connection, Some(64)).await?;
    let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
    let mut owner_changes = dbus.receive_name_owner_changed_with_args(&[(0, FPRINT)]).await?;

    let mut reader = Reader {
        connection,
        device: None,
        owner: None,
    };
    let mut machine = Machine::new();
    let backlight = Path::new(probe::BACKLIGHT_ROOT);
    let mut screen_off = probe::screen_off(backlight);
    let mut queue = VecDeque::from([Input::Screen { off: screen_off }, Input::Start]);
    let mut deadline: Option<Instant> = None;
    let mut poll = tokio::time::interval(SCREEN_POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        while let Some(input) = queue.pop_front() {
            eprintln!("fprint: {input:?}");
            for effect in machine.handle(input) {
                eprintln!("fprint:   -> {effect:?}");
                match effect {
                    Effect::ReleaseAndClaim => queue.push_back(Input::Claimed(reader.reclaim().await)),
                    Effect::StartVerify => queue.push_back(Input::VerifyStarted(reader.verify_start().await)),
                    Effect::StopVerify => reader.verify_stop().await,
                    Effect::Retry(delay) => deadline = Some(Instant::now() + delay),
                    Effect::Prompt(text) => send(output, FpUpdate::Prompt(text)).await,
                    Effect::Fail(text) => send(output, FpUpdate::Fail(text)).await,
                    Effect::Matched => {
                        reader.release().await;
                        send(output, FpUpdate::Matched).await;
                        return Ok(());
                    }
                }
            }
        }

        let retry = async {
            match deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            Some(signal) = sleep_signals.next() => {
                if let Ok(args) = signal.args() {
                    queue.push_back(Input::Sleep { start: *args.start() });
                }
            }
            _ = STOP.notified() => {
                reader.release().await;
                eprintln!("fprint: released on unlock");
                STOPPED.notify_one();
                return Ok(());
            }
            Some(change) = owner_changes.next() => {
                if let Ok(args) = change.args() {
                    let new_owner = args.new_owner().as_ref().map(|name| name.to_string());
                    if reader.owner.is_some() && new_owner != reader.owner {
                        reader.forget();
                        queue.push_back(Input::ReaderLost);
                    }
                }
            }
            Some(message) = fprint_signals.next() => {
                if let Some(input) = message.ok().and_then(|message| reader.signal(&message)) {
                    queue.push_back(input);
                }
            }
            _ = poll.tick() => {
                let off = probe::screen_off(backlight);
                if off != screen_off {
                    screen_off = off;
                    queue.push_back(Input::Screen { off });
                }
            }
            _ = retry => {
                deadline = None;
                queue.push_back(Input::RetryDue);
            }
        }
    }
}

/// The claimed fprintd device, and who owns fprintd's bus name.
struct Reader {
    connection: Connection,
    device: Option<DeviceProxy<'static>>,
    owner: Option<String>,
}

impl Reader {
    /// Drops any old claim (fprintd may have restarted) and claims again.
    async fn reclaim(&mut self) -> Result<(), FpError> {
        self.release().await;
        bounded(CALL_TIMEOUT, self.claim_fresh()).await
    }

    /// fprintd is gone: its device and claim went with it.
    fn forget(&mut self) {
        self.device = None;
        self.owner = None;
    }

    async fn claim_fresh(&mut self) -> Result<(), FpError> {
        let manager = ManagerProxy::new(&self.connection).await.map_err(|e| classify(&e))?;
        let path = manager.get_default_device().await.map_err(|e| classify(&e))?;
        let dbus = zbus::fdo::DBusProxy::new(&self.connection)
            .await
            .map_err(|e| classify(&e))?;
        let owner = dbus
            .get_name_owner(FPRINT.try_into().expect("valid bus name"))
            .await
            .map_err(|e| classify(&e.into()))?;
        self.owner = Some(owner.to_string());
        let device = DeviceProxy::builder(&self.connection)
            .path(path)
            .map_err(|e| classify(&e))?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(|e| classify(&e))?;
        device.claim("").await.map_err(|e| classify(&e))?;
        self.device = Some(device);
        Ok(())
    }

    async fn verify_start(&self) -> Result<(), FpError> {
        let Some(device) = &self.device else {
            return Err(FpError::Other("no claimed device".into()));
        };
        bounded(CALL_TIMEOUT, async {
            device.verify_start("any").await.map_err(|e| classify(&e))
        })
        .await
    }

    async fn verify_stop(&self) {
        if let Some(device) = &self.device {
            let _ = tokio::time::timeout(CALL_TIMEOUT, device.verify_stop()).await;
        }
    }

    async fn release(&mut self) {
        if let Some(device) = self.device.take() {
            let _ = tokio::time::timeout(CALL_TIMEOUT, device.verify_stop()).await;
            let _ = tokio::time::timeout(CALL_TIMEOUT, device.release()).await;
        }
    }

    /// Turns a signal from fprintd into machine input, if it is from the
    /// current owner and about our device.
    fn signal(&self, message: &Message) -> Option<Input> {
        let header = message.header();
        let sender = header.sender()?.as_str();
        if self.owner.as_deref() != Some(sender) {
            eprintln!("fprint: ignoring a signal from {sender}, not fprintd");
            return None;
        }
        if header.path()?.as_str() != self.device.as_ref()?.inner().path().as_str() {
            return None;
        }
        match header.member()?.as_str() {
            "VerifyStatus" => {
                let (result, done): (String, bool) = message.body().deserialize().ok()?;
                Some(Input::Status { result, done })
            }
            "PropertiesChanged" => {
                let (interface, changed, _): (String, HashMap<String, OwnedValue>, Vec<String>) =
                    message.body().deserialize().ok()?;
                let present = changed.get("finger-present")?.downcast_ref::<bool>().ok()?;
                (interface == DEVICE_INTERFACE && present).then_some(Input::FingerPresent)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_hung_call_times_out() {
        let result: Result<(), FpError> = bounded(Duration::from_millis(10), std::future::pending()).await;
        assert_eq!(result, Err(FpError::Other("fprintd did not answer".into())));
    }

    #[tokio::test]
    async fn a_quick_call_passes_through() {
        let result = bounded(Duration::from_secs(1), async { Ok::<u8, FpError>(7) }).await;
        assert_eq!(result, Ok(7));
    }

    #[tokio::test]
    async fn shutdown_without_a_driver_returns() {
        let started = std::time::Instant::now();
        shutdown().await;
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn no_such_device_maps() {
        assert_eq!(
            error_kind("net.reactivated.Fprint.Error.NoSuchDevice", "No devices available"),
            FpError::NoDevice
        );
    }

    #[test]
    fn no_enrolled_maps() {
        assert_eq!(
            error_kind(
                "net.reactivated.Fprint.Error.NoEnrolledPrints",
                "No fingerprints enrolled"
            ),
            FpError::NoEnrolled
        );
    }

    #[test]
    fn service_unknown_is_no_device() {
        assert_eq!(
            error_kind(
                "org.freedesktop.DBus.Error.ServiceUnknown",
                "The name is not activatable"
            ),
            FpError::NoDevice
        );
    }

    #[test]
    fn other_keeps_name() {
        assert_eq!(
            error_kind(
                "net.reactivated.Fprint.Error.Internal",
                "Device disabled to prevent overheating"
            ),
            FpError::Other("net.reactivated.Fprint.Error.Internal: Device disabled to prevent overheating".into())
        );
    }
}
