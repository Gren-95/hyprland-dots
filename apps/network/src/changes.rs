//! Tells the rest of dots-net when NetworkManager changed something worth reading again.

use std::collections::HashMap;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::mpsc;
use zbus::export::futures_core::Stream;
use zbus::zvariant::OwnedValue;
use zbus::{Connection, MatchRule, Message, MessageStream, message};

/// How long changes are gathered before one notification goes out.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// A stream of "read NetworkManager again" notifications. It ends when the bus connection is gone or the
/// subscription could not be made.
pub struct Changes {
    rx: mpsc::Receiver<()>,
}

impl Changes {
    pub async fn next(&mut self) -> Option<()> {
        self.rx.recv().await
    }
}

impl Stream for Changes {
    type Item = ();

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<()>> {
        self.rx.poll_recv(cx)
    }
}

const NM_PREFIX: &str = "org.freedesktop.NetworkManager";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// The NetworkManager interfaces whose properties the flyout reads. IP, DHCP and traffic counters change on
/// their own schedule and show nowhere.
fn is_read_interface(interface: &str) -> bool {
    matches!(
        interface.strip_prefix(NM_PREFIX),
        Some(
            "" | ".Device"
                | ".Device.Wireless"
                | ".AccessPoint"
                | ".Connection.Active"
                | ".VPN.Connection"
                | ".Settings"
                | ".Settings.Connection"
        )
    )
}

/// Whether a signal from NetworkManager changes anything the flyout shows. `properties_of` is the interface
/// named in the first argument of `org.freedesktop.DBus.Properties.PropertiesChanged`.
fn is_relevant(interface: &str, member: &str, properties_of: Option<&str>) -> bool {
    match (interface, member) {
        (PROPERTIES, "PropertiesChanged") => properties_of.is_some_and(is_read_interface),
        (_, "PropertiesChanged") => is_read_interface(interface),
        (
            _,
            "StateChanged" | "DeviceAdded" | "DeviceRemoved" | "AccessPointAdded" | "AccessPointRemoved"
            | "NewConnection" | "ConnectionRemoved" | "Updated" | "Removed",
        ) => interface.starts_with(NM_PREFIX),
        _ => false,
    }
}

/// Whether a message from the bus is a NetworkManager signal that changes what the flyout shows.
fn is_nm_change(item: &zbus::Result<Message>) -> bool {
    let Ok(message) = item else {
        return false;
    };
    let header = message.header();
    let (Some(interface), Some(member)) = (header.interface(), header.member()) else {
        return false;
    };
    let properties_of = if member.as_str() == "PropertiesChanged" {
        let body = message
            .body()
            .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>();
        body.ok().map(|(interface, _, _)| interface)
    } else {
        None
    };
    is_relevant(interface.as_str(), member.as_str(), properties_of.as_deref())
}

async fn subscribe(connection: &Connection) -> zbus::Result<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender("org.freedesktop.NetworkManager")?
        .build();
    MessageStream::for_match_rule(rule, connection, Some(256)).await
}

/// Watches NetworkManager's signals on `connection`. When the subscription cannot be made, it says so on stderr
/// and the stream is already ended.
pub async fn watch(connection: &Connection) -> Changes {
    match subscribe(connection).await {
        Ok(signals) => debounced(signals, is_nm_change, DEBOUNCE),
        Err(error) => {
            eprintln!("dots-net: cannot watch NetworkManager: {error}");
            let (_, rx) = mpsc::channel(1);
            Changes { rx }
        }
    }
}

/// The next item of a stream.
pub(crate) async fn next_item<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// Folds the relevant items of `source` into notifications: the first relevant item opens a `window`, and
/// everything arriving before it closes becomes one notification. A steady trickle of changes therefore cannot
/// hold a notification back forever. Ends with `source`, after delivering a notification that is still due.
fn debounced<S>(mut source: S, relevant: impl Fn(&S::Item) -> bool + Send + 'static, window: Duration) -> Changes
where
    S: Stream + Unpin + Send + 'static,
    S::Item: Send,
{
    let (tx, rx) = mpsc::channel(1);
    tokio::spawn(async move {
        loop {
            loop {
                tokio::select! {
                    _ = tx.closed() => return,
                    item = next_item(&mut source) => match item {
                        None => return,
                        Some(item) if relevant(&item) => break,
                        Some(_) => {}
                    },
                }
            }

            let closes = tokio::time::sleep(window);
            tokio::pin!(closes);
            let source_ended = loop {
                tokio::select! {
                    _ = tx.closed() => return,
                    _ = &mut closes => break false,
                    item = next_item(&mut source) => if item.is_none() { break true },
                }
            };

            // A full channel already holds a notification the reader has not taken yet: this one folds into it.
            if matches!(tx.try_send(()), Err(mpsc::error::TrySendError::Closed(()))) || source_ended {
                return;
            }
        }
    });
    Changes { rx }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    const WINDOW: Duration = Duration::from_millis(40);

    /// A test source of numbers.
    struct Numbers(mpsc::Receiver<u32>);

    impl Stream for Numbers {
        type Item = u32;

        fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<u32>> {
            self.0.poll_recv(cx)
        }
    }

    fn even_numbers() -> (mpsc::Sender<u32>, Changes) {
        let (tx, rx) = mpsc::channel(32);
        (tx, debounced(Numbers(rx), |n| n % 2 == 0, WINDOW))
    }

    async fn nothing_within(changes: &mut Changes) -> bool {
        timeout(WINDOW * 4, changes.next()).await.is_err()
    }

    #[tokio::test]
    async fn a_burst_becomes_one_change() {
        let (tx, mut changes) = even_numbers();
        for n in [2, 4, 6, 8, 10] {
            tx.send(n).await.unwrap();
        }
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(Some(())));
        assert!(nothing_within(&mut changes).await);
    }

    #[tokio::test]
    async fn the_change_waits_for_the_window() {
        let (tx, mut changes) = even_numbers();
        let started = std::time::Instant::now();
        tx.send(2).await.unwrap();
        changes.next().await.unwrap();
        assert!(started.elapsed() >= WINDOW);
    }

    #[tokio::test]
    async fn irrelevant_items_notify_nobody() {
        let (tx, mut changes) = even_numbers();
        for n in [1, 3, 5] {
            tx.send(n).await.unwrap();
        }
        assert!(nothing_within(&mut changes).await);
    }

    #[tokio::test]
    async fn a_later_item_notifies_again() {
        let (tx, mut changes) = even_numbers();
        tx.send(2).await.unwrap();
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(Some(())));
        tx.send(4).await.unwrap();
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(Some(())));
    }

    #[tokio::test]
    async fn a_pending_change_is_delivered_before_the_stream_ends() {
        let (tx, mut changes) = even_numbers();
        tx.send(2).await.unwrap();
        drop(tx);
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(Some(())));
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(None));
    }

    #[tokio::test]
    async fn ends_when_the_source_ends() {
        let (tx, mut changes) = even_numbers();
        drop(tx);
        assert_eq!(timeout(Duration::from_secs(2), changes.next()).await, Ok(None));
    }

    const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
    const NM: &str = "org.freedesktop.NetworkManager";

    #[test]
    fn property_changes_count_for_the_interfaces_the_flyout_reads() {
        for interface in [
            "org.freedesktop.NetworkManager",
            "org.freedesktop.NetworkManager.Device",
            "org.freedesktop.NetworkManager.Device.Wireless",
            "org.freedesktop.NetworkManager.AccessPoint",
            "org.freedesktop.NetworkManager.Connection.Active",
            "org.freedesktop.NetworkManager.VPN.Connection",
            "org.freedesktop.NetworkManager.Settings",
            "org.freedesktop.NetworkManager.Settings.Connection",
        ] {
            assert!(
                is_relevant(PROPERTIES, "PropertiesChanged", Some(interface)),
                "{interface}"
            );
        }
    }

    #[test]
    fn address_and_traffic_property_changes_do_not_count() {
        for interface in [
            "org.freedesktop.NetworkManager.IP4Config",
            "org.freedesktop.NetworkManager.IP6Config",
            "org.freedesktop.NetworkManager.DHCP4Config",
            "org.freedesktop.NetworkManager.Device.Statistics",
        ] {
            assert!(
                !is_relevant(PROPERTIES, "PropertiesChanged", Some(interface)),
                "{interface}"
            );
        }
        assert!(!is_relevant(PROPERTIES, "PropertiesChanged", None));
    }

    #[test]
    fn legacy_per_interface_property_signals_count() {
        assert!(is_relevant(
            "org.freedesktop.NetworkManager.Device",
            "PropertiesChanged",
            None
        ));
        assert!(!is_relevant(
            "org.freedesktop.NetworkManager.IP4Config",
            "PropertiesChanged",
            None
        ));
    }

    #[test]
    fn devices_access_points_and_connections_coming_and_going_count() {
        for (interface, member) in [
            (NM, "StateChanged"),
            (NM, "DeviceAdded"),
            (NM, "DeviceRemoved"),
            ("org.freedesktop.NetworkManager.Device.Wireless", "AccessPointAdded"),
            ("org.freedesktop.NetworkManager.Device.Wireless", "AccessPointRemoved"),
            ("org.freedesktop.NetworkManager.Settings", "NewConnection"),
            ("org.freedesktop.NetworkManager.Settings", "ConnectionRemoved"),
            ("org.freedesktop.NetworkManager.Settings.Connection", "Updated"),
            ("org.freedesktop.NetworkManager.Settings.Connection", "Removed"),
            ("org.freedesktop.NetworkManager.Connection.Active", "StateChanged"),
        ] {
            assert!(is_relevant(interface, member, None), "{interface}.{member}");
        }
    }

    #[test]
    fn other_signals_do_not_count() {
        assert!(!is_relevant(NM, "CheckPermissions", None));
        assert!(!is_relevant(
            "org.freedesktop.DBus.ObjectManager",
            "InterfacesAdded",
            None
        ));
        assert!(!is_relevant("org.example.Other", "StateChanged", None));
    }
}
