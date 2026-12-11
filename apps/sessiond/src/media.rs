//! `dots-sessiond media next|previous|play-pause|stop`: the media keys, over MPRIS (what playerctl did). The command
//! goes to the player that is playing, else to the first one.

use zbus::Connection;

const PLAYER_PREFIX: &str = "org.mpris.MediaPlayer2.";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";

pub const USAGE: &str = "usage: dots-sessiond media next|previous|play-pause|stop";

/// The MPRIS method of a command.
pub fn method(command: &str) -> Option<&'static str> {
    match command {
        "next" => Some("Next"),
        "previous" => Some("Previous"),
        "play-pause" => Some("PlayPause"),
        "stop" => Some("Stop"),
        _ => None,
    }
}

/// The player to send to, of (bus name, playback status): the first playing, else the first.
pub fn pick(players: &[(String, String)]) -> Option<&str> {
    players
        .iter()
        .find(|(_, status)| status == "Playing")
        .or_else(|| players.first())
        .map(|(name, _)| name.as_str())
}

async fn status(session: &Connection, name: &str) -> String {
    let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(session)
        .destination(name)
        .and_then(|builder| builder.path(PLAYER_PATH))
        .and_then(|builder| builder.interface(PLAYER_INTERFACE))
        .map(|builder| builder.cache_properties(zbus::proxy::CacheProperties::No));
    let Ok(builder) = proxy else { return String::new() };
    let Ok(proxy) = builder.build().await else {
        return String::new();
    };
    proxy.get_property("PlaybackStatus").await.unwrap_or_default()
}

pub async fn command(method: &str) -> Result<(), String> {
    let failed = |error: zbus::Error| format!("media: {error}");
    let session = Connection::session().await.map_err(failed)?;
    let dbus = zbus::fdo::DBusProxy::new(&session).await.map_err(failed)?;
    let mut names: Vec<String> = dbus
        .list_names()
        .await
        .map_err(|error| failed(error.into()))?
        .into_iter()
        .map(|name| name.to_string())
        .filter(|name| name.starts_with(PLAYER_PREFIX))
        .collect();
    names.sort();
    let mut players = Vec::new();
    for name in names {
        let status = status(&session, &name).await;
        players.push((name, status));
    }
    let Some(player) = pick(&players) else {
        return Err("media: no player is running".to_owned());
    };
    session
        .call_method(Some(player), PLAYER_PATH, Some(PLAYER_INTERFACE), method, &())
        .await
        .map(drop)
        .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn players(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(name, status)| (name.to_string(), status.to_string()))
            .collect()
    }

    #[test]
    fn the_playing_player_gets_the_key() {
        let list = players(&[
            ("org.mpris.MediaPlayer2.a", "Paused"),
            ("org.mpris.MediaPlayer2.b", "Playing"),
        ]);
        assert_eq!(pick(&list), Some("org.mpris.MediaPlayer2.b"));
    }

    #[test]
    fn otherwise_the_first() {
        let list = players(&[
            ("org.mpris.MediaPlayer2.a", "Paused"),
            ("org.mpris.MediaPlayer2.b", "Stopped"),
        ]);
        assert_eq!(pick(&list), Some("org.mpris.MediaPlayer2.a"));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn commands_are_mpris_methods() {
        assert_eq!(method("play-pause"), Some("PlayPause"));
        assert_eq!(method("previous"), Some("Previous"));
        assert_eq!(method("louder"), None);
    }
}
