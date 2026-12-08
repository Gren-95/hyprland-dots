//! Now playing on the lock screen, straight from MPRIS on the session bus
//! (what hyprlock-status.sh title|artist and hyprlock-art.sh did with
//! playerctl, curl and magick).

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, Stream};
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedValue;

/// Title and artist longer than this are cut, as hyprlock-status.sh did.
pub const MAX_CHARS: usize = 42;
const PLAYER_PREFIX: &str = "org.mpris.MediaPlayer2.";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
/// How often the players are looked at; a D-Bus round trip, no process.
const POLL: Duration = Duration::from_secs(2);
const DOWNLOAD_LIMIT: &str = "5";

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub bus_name: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArtSource {
    File(PathBuf),
    Web(String),
}

/// What the lock screen shows; `None` from the stream when nothing plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub art: Option<Vec<u8>>,
}

pub fn is_player(bus_name: &str) -> bool {
    bus_name.starts_with(PLAYER_PREFIX)
}

/// The player to show: the first one playing, else the first one.
pub fn pick(players: &[Player]) -> Option<&str> {
    players
        .iter()
        .find(|player| player.status == "Playing")
        .or_else(|| players.first())
        .map(|player| player.bus_name.as_str())
}

pub fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_CHARS {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn art_source(url: &str) -> Option<ArtSource> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some(ArtSource::File(PathBuf::from(percent_decode(path))));
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        return Some(ArtSource::Web(url.to_string()));
    }
    None
}

async fn fetch_art(source: &ArtSource) -> Option<Vec<u8>> {
    let bytes = match source {
        ArtSource::File(path) => tokio::fs::read(path).await.ok()?,
        ArtSource::Web(url) => {
            let out = tokio::process::Command::new("curl")
                .args(["-fsSL", "--max-time", DOWNLOAD_LIMIT, "--", url])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output()
                .await
                .ok()?;
            out.status.success().then_some(out.stdout)?
        }
    };
    (!bytes.is_empty()).then_some(bytes)
}

async fn player_proxy<'a>(connection: &zbus::Connection, name: &'a str) -> zbus::Result<zbus::Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(name)?
        .path(PLAYER_PATH)?
        .interface(PLAYER_INTERFACE)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

fn text(metadata: &HashMap<String, OwnedValue>, key: &str) -> String {
    metadata
        .get(key)
        .and_then(|value| String::try_from(value.try_clone().ok()?).ok())
        .unwrap_or_default()
}

fn artists(metadata: &HashMap<String, OwnedValue>) -> String {
    metadata
        .get("xesam:artist")
        .and_then(|value| Vec::<String>::try_from(value.try_clone().ok()?).ok())
        .map(|names| names.join(", "))
        .unwrap_or_default()
}

/// The chosen player's title, artist and art URL, or `None` without one.
async fn look(connection: &zbus::Connection) -> Option<(String, String, String)> {
    let dbus = zbus::fdo::DBusProxy::new(connection).await.ok()?;
    let mut players = Vec::new();
    for name in dbus.list_names().await.ok()? {
        if !is_player(name.as_str()) {
            continue;
        }
        let Ok(proxy) = player_proxy(connection, name.as_str()).await else {
            continue;
        };
        let status: String = proxy.get_property("PlaybackStatus").await.unwrap_or_default();
        players.push(Player {
            bus_name: name.to_string(),
            status,
        });
    }
    players.sort_by(|a, b| a.bus_name.cmp(&b.bus_name));
    let chosen = pick(&players)?.to_string();
    let proxy = player_proxy(connection, &chosen).await.ok()?;
    let metadata: HashMap<String, OwnedValue> = proxy.get_property("Metadata").await.ok()?;
    Some((
        shorten(&text(&metadata, "xesam:title")),
        shorten(&artists(&metadata)),
        text(&metadata, "mpris:artUrl"),
    ))
}

/// Now playing, sent whenever it changes; ends only without a session bus.
pub fn updates() -> impl Stream<Item = Option<NowPlaying>> {
    iced::stream::channel(4, async move |mut output: Sender<Option<NowPlaying>>| {
        let Ok(connection) = zbus::Connection::session().await else {
            eprintln!("media: no session bus");
            return;
        };
        let mut last: Option<(String, String, String)> = None;
        let mut art: Option<Vec<u8>> = None;
        let mut first = true;
        loop {
            let now = look(&connection).await;
            if first || now != last {
                let art_url = now.as_ref().map(|(_, _, url)| url.as_str());
                if last.as_ref().map(|(_, _, url)| url.as_str()) != art_url || first {
                    art = match art_url.and_then(art_source) {
                        Some(source) => fetch_art(&source).await,
                        None => None,
                    };
                }
                let update = now.clone().map(|(title, artist, _)| NowPlaying {
                    title,
                    artist,
                    art: art.clone(),
                });
                if output.send(update).await.is_err() {
                    return;
                }
                last = now;
                first = false;
            }
            tokio::time::sleep(POLL).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, status: &str) -> Player {
        Player {
            bus_name: name.to_string(),
            status: status.to_string(),
        }
    }

    #[test]
    fn a_playing_player_wins() {
        let players = [player("a", "Paused"), player("b", "Playing"), player("c", "Playing")];
        assert_eq!(pick(&players), Some("b"));
    }

    #[test]
    fn otherwise_the_first() {
        let players = [player("a", "Paused"), player("b", "Stopped")];
        assert_eq!(pick(&players), Some("a"));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let long = "x".repeat(50);
        let cut = shorten(&long);
        assert_eq!(cut.chars().count(), MAX_CHARS);
        assert!(cut.ends_with('…'));
        assert_eq!(shorten("short"), "short");
        assert_eq!(shorten(&"ä".repeat(MAX_CHARS)), "ä".repeat(MAX_CHARS));
    }

    #[test]
    fn file_art_is_decoded() {
        assert_eq!(
            art_source("file:///srv/My%20Music/c%C3%B6ver.jpg"),
            Some(ArtSource::File("/srv/My Music/cöver.jpg".into()))
        );
    }

    #[test]
    fn web_art_is_downloaded() {
        assert_eq!(
            art_source("https://i.ytimg.com/vi/x/hq.jpg"),
            Some(ArtSource::Web("https://i.ytimg.com/vi/x/hq.jpg".into()))
        );
        assert_eq!(
            art_source("http://a/b.png"),
            Some(ArtSource::Web("http://a/b.png".into()))
        );
    }

    #[test]
    fn other_art_is_nothing() {
        assert_eq!(art_source(""), None);
        assert_eq!(art_source("data:image/png;base64,AAAA"), None);
    }

    #[test]
    fn mpris_names_are_players() {
        assert!(is_player("org.mpris.MediaPlayer2.firefox.instance_1_42"));
        assert!(!is_player("org.freedesktop.Notifications"));
        assert!(!is_player(":1.42"));
    }
}
