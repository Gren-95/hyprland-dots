//! Desktop notifications over `org.freedesktop.Notifications` on the session bus, the way
//! `config/scripts/lib/notify.sh` sends them with `notify-send`: one app name for every notification of the dots, and
//! a replace key so that a newer notification takes the place of an older one with the same key instead of stacking.

use std::collections::HashMap;

use zbus::Connection;

use crate::stream::next_item;
use zbus::zvariant::Value;

/// The app name every notification of the dots carries.
const APP_NAME: &str = "hyprland-dots";
/// The hint that makes a notification replace the one before it with the same value.
const REPLACE_KEY_HINT: &str = "x-canonical-private-synchronous";
/// The hint that names the image of a notification: a file path or an icon name.
const IMAGE_PATH_HINT: &str = "image-path";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    /// The value of the `urgency` hint.
    fn hint(self) -> u8 {
        match self {
            Urgency::Low => 0,
            Urgency::Normal => 1,
            Urgency::Critical => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub urgency: Urgency,
    /// Notifications sharing a key replace each other.
    pub key: String,
    /// A freedesktop icon name.
    pub icon: String,
    pub title: &'static str,
    pub body: String,
}

impl Notification {
    /// The hints of the call. The icon goes in `image-path` and `app_icon` stays empty: that is what `notify-send` does
    /// for a server that speaks version 1.2 of the specification, as Quickshell does, so the shell draws the icon as
    /// it draws the ones of the scripts.
    fn hints(&self) -> HashMap<&'static str, Value<'static>> {
        let mut hints = HashMap::from([
            ("urgency", Value::U8(self.urgency.hint())),
            (REPLACE_KEY_HINT, Value::from(self.key.clone())),
        ]);
        if !self.icon.is_empty() {
            hints.insert(IMAGE_PATH_HINT, Value::from(self.icon.clone()));
        }
        hints
    }
}

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    // The arguments are the ones of the specification's `Notify` call.
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    #[zbus(signal)]
    fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;

    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

/// Sends notifications to whatever notification daemon owns the name on the session bus.
#[derive(Clone)]
pub struct Notifier {
    proxy: NotificationsProxy<'static>,
}

impl Notifier {
    pub async fn connect(session: &Connection) -> zbus::Result<Self> {
        Ok(Self {
            proxy: NotificationsProxy::new(session).await?,
        })
    }

    /// Shows the notification; the daemon's own timeout applies.
    pub async fn send(&self, notification: &Notification) -> zbus::Result<()> {
        self.send_for(notification, -1).await
    }

    /// Shows the notification with one button and waits until it is closed; whether the button was pressed.
    pub async fn ask(&self, notification: &Notification, action: &str, label: &str) -> zbus::Result<bool> {
        // Listening starts before the notification is shown, so a quick press is not missed.
        let mut pressed = self.proxy.receive_action_invoked().await?;
        let mut closed = self.proxy.receive_notification_closed().await?;
        let id = self
            .proxy
            .notify(
                APP_NAME,
                0,
                "",
                notification.title,
                &notification.body,
                &[action, label],
                notification.hints(),
                -1,
            )
            .await?;
        loop {
            tokio::select! {
                signal = next_item(&mut pressed) => {
                    let Some(signal) = signal else { return Ok(false) };
                    let args = signal.args()?;
                    if args.id == id && args.action_key == action {
                        return Ok(true);
                    }
                }
                signal = next_item(&mut closed) => {
                    let Some(signal) = signal else { return Ok(false) };
                    if signal.args()?.id == id {
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// Shows the notification for `timeout_ms` milliseconds (-1: the daemon's own timeout).
    pub async fn send_for(&self, notification: &Notification, timeout_ms: i32) -> zbus::Result<()> {
        self.proxy
            .notify(
                APP_NAME,
                0,
                "",
                notification.title,
                &notification.body,
                &[],
                notification.hints(),
                timeout_ms,
            )
            .await
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notification(urgency: Urgency, key: &'static str) -> Notification {
        Notification {
            urgency,
            key: key.into(),
            icon: "battery-low".to_owned(),
            title: "Battery Low",
            body: "19% remaining".to_owned(),
        }
    }

    #[test]
    fn urgency_hints_are_the_values_the_specification_names() {
        assert_eq!(Urgency::Low.hint(), 0);
        assert_eq!(Urgency::Normal.hint(), 1);
        assert_eq!(Urgency::Critical.hint(), 2);
    }

    #[test]
    fn hints_carry_the_urgency_as_a_byte() {
        let hints = notification(Urgency::Critical, "battery").hints();
        assert_eq!(hints.get("urgency"), Some(&Value::U8(2)));
    }

    #[test]
    fn hints_carry_the_replace_key_as_a_string() {
        let hints = notification(Urgency::Normal, "battery").hints();
        assert_eq!(
            hints.get("x-canonical-private-synchronous"),
            Some(&Value::from("battery"))
        );
    }

    #[test]
    fn hints_carry_the_icon_as_the_image_path() {
        let hints = notification(Urgency::Normal, "battery").hints();
        assert_eq!(hints.get("image-path"), Some(&Value::from("battery-low")));
    }

    #[test]
    fn hints_leave_out_an_empty_icon() {
        let mut quiet = notification(Urgency::Normal, "battery");
        quiet.icon = String::new();
        assert_eq!(quiet.hints().get("image-path"), None);
    }

    #[test]
    fn hints_have_nothing_else() {
        assert_eq!(notification(Urgency::Low, "battery").hints().len(), 3);
    }

    #[test]
    fn the_app_name_is_the_one_of_the_scripts() {
        assert_eq!(APP_NAME, "hyprland-dots");
    }
}
