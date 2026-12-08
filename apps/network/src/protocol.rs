//! The JSON-lines protocol between Quickshell and `dots-net serve`: one JSON
//! object per line, UTF-8, commands on stdin and events on stdout.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::error::Category;

/// A line from Quickshell: `{"cmd":"connect","ssid":"Home","password":"..."}`.
///
/// `Debug` is written by hand so that no password reaches a log or a test failure message.
#[derive(Deserialize, Clone, PartialEq)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum Command {
    Scan,
    Wifi { on: bool },
    Connect { ssid: String, password: Option<String> },
    Activate { uuid: String },
    Disconnect { uuid: String },
    Forget { uuid: String },
    Vpn { uuid: String, on: bool },
    Tailscale { on: bool },
    Secret { id: u64, password: String },
    Cancel { id: u64 },
    Pause { on: bool },
}

const REDACTED: &str = "<redacted>";

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scan => f.write_str("Scan"),
            Self::Wifi { on } => f.debug_struct("Wifi").field("on", on).finish(),
            Self::Connect { ssid, password } => f
                .debug_struct("Connect")
                .field("ssid", ssid)
                .field("password", &password.as_ref().map(|_| REDACTED))
                .finish(),
            Self::Activate { uuid } => f.debug_struct("Activate").field("uuid", uuid).finish(),
            Self::Disconnect { uuid } => f.debug_struct("Disconnect").field("uuid", uuid).finish(),
            Self::Forget { uuid } => f.debug_struct("Forget").field("uuid", uuid).finish(),
            Self::Vpn { uuid, on } => f.debug_struct("Vpn").field("uuid", uuid).field("on", on).finish(),
            Self::Tailscale { on } => f.debug_struct("Tailscale").field("on", on).finish(),
            Self::Secret { id, password: _ } => f
                .debug_struct("Secret")
                .field("id", id)
                .field("password", &REDACTED)
                .finish(),
            Self::Cancel { id } => f.debug_struct("Cancel").field("id", id).finish(),
            Self::Pause { on } => f.debug_struct("Pause").field("on", on).finish(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct WifiState {
    pub available: bool,
    pub enabled: bool,
    pub scanning: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Network {
    pub ssid: String,
    pub signal: u8,
    pub secured: bool,
    /// UUID of the saved connection for this network.
    pub saved: Option<String>,
    pub active: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Wired {
    pub available: bool,
    pub connected: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Vpn {
    pub uuid: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Tailscale {
    pub installed: bool,
    pub running: bool,
    pub tailnet: String,
}

/// Everything the flyout draws, sent in full on every change.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct State {
    pub wifi: WifiState,
    pub networks: Vec<Network>,
    pub wired: Wired,
    pub vpns: Vec<Vpn>,
    pub tailscale: Tailscale,
    pub connecting: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum SecretKind {
    Wifi,
    Other,
}

/// A line to Quickshell, externally tagged: `{"state":{...}}`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    State(State),
    Secret {
        id: u64,
        name: String,
        kind: SecretKind,
        retry: bool,
    },
    Result {
        cmd: String,
        ok: bool,
        error: Option<String>,
    },
    Toast {
        text: String,
        key: Option<String>,
    },
    /// A `secret` request that ended without the user's answer (its deadline passed, or NetworkManager took it
    /// back): its prompt closes. `{"secret-gone":{"id":7}}`
    SecretGone {
        id: u64,
    },
}

/// The only error texts `parse_command` returns. They never contain a value from the line, because a line can
/// carry a password in any field.
pub(crate) const INVALID_JSON: &str = "invalid JSON";
const INVALID_COMMAND: &str = "invalid command";

pub fn parse_command(line: &str) -> Result<Command, String> {
    serde_json::from_str(line).map_err(|e| {
        match e.classify() {
            Category::Data => INVALID_COMMAND,
            Category::Io | Category::Syntax | Category::Eof => INVALID_JSON,
        }
        .to_string()
    })
}

/// The event as one line of JSON, without the trailing newline.
pub fn event_line(e: &Event) -> String {
    // serde_json escapes newlines inside strings, and these types have string keys only, so this cannot fail.
    serde_json::to_string(e).expect("events always serialise")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn parses_every_command() {
        let cases = [
            (r#"{"cmd":"scan"}"#, Command::Scan),
            (r#"{"cmd":"wifi","on":true}"#, Command::Wifi { on: true }),
            (r#"{"cmd":"wifi","on":false}"#, Command::Wifi { on: false }),
            (
                r#"{"cmd":"connect","ssid":"Café","password":"p w"}"#,
                Command::Connect {
                    ssid: "Café".into(),
                    password: Some("p w".into()),
                },
            ),
            (
                r#"{"cmd":"connect","ssid":"Open"}"#,
                Command::Connect {
                    ssid: "Open".into(),
                    password: None,
                },
            ),
            (
                r#"{"cmd":"connect","ssid":"Open","password":null}"#,
                Command::Connect {
                    ssid: "Open".into(),
                    password: None,
                },
            ),
            (
                r#"{"cmd":"activate","uuid":"u-1"}"#,
                Command::Activate { uuid: "u-1".into() },
            ),
            (
                r#"{"cmd":"disconnect","uuid":"u-2"}"#,
                Command::Disconnect { uuid: "u-2".into() },
            ),
            (
                r#"{"cmd":"forget","uuid":"u-3"}"#,
                Command::Forget { uuid: "u-3".into() },
            ),
            (
                r#"{"cmd":"vpn","uuid":"u-4","on":true}"#,
                Command::Vpn {
                    uuid: "u-4".into(),
                    on: true,
                },
            ),
            (r#"{"cmd":"tailscale","on":false}"#, Command::Tailscale { on: false }),
            (
                r#"{"cmd":"secret","id":7,"password":"pässword \"quoted\""}"#,
                Command::Secret {
                    id: 7,
                    password: "pässword \"quoted\"".into(),
                },
            ),
            (r#"{"cmd":"cancel","id":7}"#, Command::Cancel { id: 7 }),
            (r#"{"cmd":"pause","on":true}"#, Command::Pause { on: true }),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_command(line), Ok(expected), "line: {line}");
        }
    }

    #[test]
    fn rejects_unknown_command() {
        assert_eq!(parse_command(r#"{"cmd":"x"}"#), Err(INVALID_COMMAND.to_string()));
        assert_eq!(
            parse_command(r#"{"cmd":"wifi"}"#),
            Err(INVALID_COMMAND.to_string()),
            "missing field"
        );
        assert_eq!(
            parse_command(r#"{"on":true}"#),
            Err(INVALID_COMMAND.to_string()),
            "missing cmd"
        );
        assert_eq!(parse_command("scan"), Err(INVALID_JSON.to_string()), "not JSON");
        assert_eq!(parse_command(""), Err(INVALID_JSON.to_string()), "empty line");
    }

    #[test]
    fn parse_errors_never_echo_values_from_the_line() {
        let secret = "hunter2";
        let lines = [
            // a password (or id) of the wrong type, in every JSON shape
            r#"{"cmd":"secret","id":1,"password":12345678}"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":true}"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":null}"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":["hunter2"]}"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":{"hunter2":"hunter2"}}"#.to_string(),
            r#"{"cmd":"connect","ssid":"Home","password":987654321}"#.to_string(),
            r#"{"cmd":"connect","ssid":["hunter2"],"password":"hunter2"}"#.to_string(),
            // a password string sitting where a number or boolean belongs
            r#"{"cmd":"secret","id":"hunter2","password":"hunter2"}"#.to_string(),
            r#"{"cmd":"cancel","id":"hunter2"}"#.to_string(),
            r#"{"cmd":"wifi","on":"hunter2"}"#.to_string(),
            r#"{"cmd":"secret","id":-5,"password":"hunter2"}"#.to_string(),
            r#"{"cmd":"secret","id":1.5,"password":"hunter2"}"#.to_string(),
            // a missing field next to a password
            r#"{"cmd":"secret","password":"hunter2"}"#.to_string(),
            // an unknown command, and a command that is not a string
            r#"{"cmd":"hunter2","password":"hunter2"}"#.to_string(),
            r#"{"cmd":7654321,"password":"hunter2"}"#.to_string(),
            // broken JSON that already holds the password
            r#"{"cmd":"secret","id":1,"password":"hunter2"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":"hunter2"} hunter2"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":hunter2}"#.to_string(),
            r#"{"cmd":"secret","id":1,"password":"hun\qter2"}"#.to_string(),
            r#"hunter2"#.to_string(),
        ];
        for line in lines {
            let error = parse_command(&line).expect_err(&line);
            for value in [secret, "12345678", "987654321", "7654321", "true", "null", "-5", "1.5"] {
                assert!(!error.contains(value), "{error:?} echoes {value:?} from {line:?}");
            }
            assert!(
                error == INVALID_JSON || error == INVALID_COMMAND,
                "not a fixed message: {error:?}"
            );
        }
    }

    #[test]
    fn debug_output_redacts_passwords() {
        let password = "hunter2";
        let commands = [
            Command::Connect {
                ssid: "Home".into(),
                password: Some(password.into()),
            },
            Command::Secret {
                id: 9,
                password: password.into(),
            },
        ];
        for command in commands {
            for text in [format!("{command:?}"), format!("{command:#?}")] {
                assert!(!text.contains(password), "password printed: {text}");
                assert!(text.contains("<redacted>"), "no redaction marker: {text}");
            }
        }
        assert_eq!(
            format!(
                "{:?}",
                Command::Secret {
                    id: 9,
                    password: password.into()
                }
            ),
            r#"Secret { id: 9, password: "<redacted>" }"#
        );
        assert_eq!(
            format!(
                "{:?}",
                Command::Connect {
                    ssid: "Home".into(),
                    password: Some(password.into())
                }
            ),
            r#"Connect { ssid: "Home", password: Some("<redacted>") }"#
        );
        // an open network stays distinguishable from a password that was sent
        assert_eq!(
            format!(
                "{:?}",
                Command::Connect {
                    ssid: "Home".into(),
                    password: None
                }
            ),
            r#"Connect { ssid: "Home", password: None }"#
        );
    }

    #[test]
    fn debug_output_of_the_other_commands_is_unchanged() {
        assert_eq!(format!("{:?}", Command::Scan), "Scan");
        assert_eq!(format!("{:?}", Command::Wifi { on: true }), "Wifi { on: true }");
        assert_eq!(
            format!("{:?}", Command::Activate { uuid: "u".into() }),
            r#"Activate { uuid: "u" }"#
        );
        assert_eq!(
            format!(
                "{:?}",
                Command::Vpn {
                    uuid: "u".into(),
                    on: false
                }
            ),
            r#"Vpn { uuid: "u", on: false }"#
        );
        assert_eq!(format!("{:?}", Command::Cancel { id: 4 }), "Cancel { id: 4 }");
    }

    fn sample_state() -> State {
        State {
            wifi: WifiState {
                available: true,
                enabled: true,
                scanning: false,
            },
            networks: vec![Network {
                ssid: "Café\nnet".into(),
                signal: 72,
                secured: true,
                saved: Some("u-1".into()),
                active: true,
            }],
            wired: Wired {
                available: true,
                connected: false,
            },
            vpns: vec![Vpn {
                uuid: "u-2".into(),
                name: "Work".into(),
                kind: "wireguard".into(),
                active: false,
            }],
            tailscale: Tailscale {
                installed: true,
                running: true,
                tailnet: "example.ts.net".into(),
            },
            connecting: Some("Café\nnet".into()),
            error: None,
        }
    }

    #[test]
    fn event_lines_are_single_line_json() {
        let events = [
            Event::State(State::default()),
            Event::State(sample_state()),
            Event::Secret {
                id: 3,
                name: "Home\r\n".into(),
                kind: SecretKind::Wifi,
                retry: true,
            },
            Event::Secret {
                id: 4,
                name: "Work".into(),
                kind: SecretKind::Other,
                retry: false,
            },
            Event::Result {
                cmd: "connect".into(),
                ok: false,
                error: Some("no\nnetwork".into()),
            },
            Event::Result {
                cmd: "scan".into(),
                ok: true,
                error: None,
            },
            Event::Toast {
                text: "VPN up\u{2028}Work".into(),
                key: Some("vpn".into()),
            },
            Event::Toast {
                text: "Wi-Fi disconnected".into(),
                key: None,
            },
            Event::SecretGone { id: 5 },
        ];
        for event in events {
            let line = event_line(&event);
            assert!(!line.contains('\n') && !line.contains('\r'), "not one line: {line:?}");
            let parsed: Event = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"));
            assert_eq!(parsed, event, "line: {line}");
        }
    }

    #[test]
    fn event_lines_use_the_documented_field_names() {
        let state: Value = serde_json::from_str(&event_line(&Event::State(sample_state()))).unwrap();
        assert_eq!(
            state,
            json!({"state": {
                "wifi": {"available": true, "enabled": true, "scanning": false},
                "networks": [{"ssid": "Café\nnet", "signal": 72, "secured": true, "saved": "u-1", "active": true}],
                "wired": {"available": true, "connected": false},
                "vpns": [{"uuid": "u-2", "name": "Work", "kind": "wireguard", "active": false}],
                "tailscale": {"installed": true, "running": true, "tailnet": "example.ts.net"},
                "connecting": "Café\nnet",
                "error": null,
            }})
        );

        let secret = Event::Secret {
            id: 3,
            name: "Home".into(),
            kind: SecretKind::Wifi,
            retry: true,
        };
        assert_eq!(
            event_line(&secret),
            r#"{"secret":{"id":3,"name":"Home","kind":"wifi","retry":true}}"#
        );

        let result = Event::Result {
            cmd: "vpn".into(),
            ok: false,
            error: Some("boom".into()),
        };
        assert_eq!(
            event_line(&result),
            r#"{"result":{"cmd":"vpn","ok":false,"error":"boom"}}"#
        );

        let toast = Event::Toast {
            text: "VPN up".into(),
            key: Some("vpn".into()),
        };
        assert_eq!(event_line(&toast), r#"{"toast":{"text":"VPN up","key":"vpn"}}"#);

        assert_eq!(event_line(&Event::SecretGone { id: 7 }), r#"{"secret-gone":{"id":7}}"#);
    }
}
