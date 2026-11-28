//! Optional services on the Services panel: a short list of services this
//! desktop does not need, each with what it does and what stops working
//! without it, so they can be turned off to keep idle memory and CPU low.
//! Only installed ones show. System services are switched with `systemctl
//! enable/disable --now` (systemd asks for the password through polkit),
//! sockets and paths with them so nothing starts them again; user services
//! that D-Bus starts are masked; a D-Bus service without a unit (GNOME
//! Online Accounts) is turned off with an override in
//! ~/.local/share/dbus-1/services that cannot start. Docker can also start
//! on demand through docker.socket.

use std::path::PathBuf;

use iced::{Element, Length, Task};
use lucide_iced::bytes as ico;

use crate::store::home;
use crate::system::{self, args};
use crate::ui::{self, Icon};

/// How a service is switched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// System units, the first being the service: all enabled or disabled
    /// together.
    System(&'static [&'static str]),
    /// User units that D-Bus starts: masked when off.
    UserMasked(&'static [&'static str]),
    /// A session D-Bus service without a unit: (bus name, process name).
    DBus(&'static str, &'static str),
    /// Docker: off, on demand (docker.socket) or always.
    Docker,
}

pub struct Optional {
    pub id: &'static str,
    pub label: &'static str,
    /// What it does and what stops working without it.
    pub about: &'static str,
    pub glyph: Icon,
    pub kind: Kind,
}

const DOCKER_UNITS: &[&str] = &["docker.service", "docker.socket", "containerd.service"];

pub const OPTIONAL: &[Optional] = &[
    Optional {
        id: "docker",
        label: "Docker",
        about: "Containers; on demand starts it at the first docker command",
        glyph: ico::CONTAINER,
        kind: Kind::Docker,
    },
    Optional {
        id: "teamviewer",
        label: "TeamViewer daemon",
        about: "Remote access; when off, opening TeamViewer starts it for that session",
        glyph: ico::MONITOR_SMARTPHONE,
        kind: Kind::System(&["teamviewerd.service"]),
    },
    Optional {
        id: "cups",
        label: "Printing",
        about: "CUPS; printers do not work while off",
        glyph: ico::PRINTER,
        kind: Kind::System(&["cups.service", "cups.socket", "cups.path"]),
    },
    Optional {
        id: "powerstation",
        label: "Handheld power control",
        about: "PowerStation sets the power limits of handheld PCs; nothing uses it on a laptop",
        glyph: ico::GAMEPAD_2,
        kind: Kind::System(&["powerstation.service"]),
    },
    Optional {
        id: "switcheroo",
        label: "Graphics switching",
        about: "switcheroo-control picks the dedicated GPU for apps; nothing to pick with one GPU",
        glyph: ico::MICROCHIP,
        kind: Kind::System(&["switcheroo-control.service"]),
    },
    Optional {
        id: "localsearch",
        label: "File indexer",
        about: "LocalSearch indexes files; search in Files still works, more slowly",
        glyph: ico::FILE_SEARCH,
        kind: Kind::UserMasked(&["localsearch-3.service", "localsearch-control-3.service"]),
    },
    Optional {
        id: "goa",
        label: "Online accounts",
        about: "GNOME Online Accounts; Google and other accounts in GNOME apps stop working",
        glyph: ico::CLOUD,
        kind: Kind::DBus("org.gnome.OnlineAccounts", "goa-daemon"),
    },
];

/// Docker's modes: (state, label).
pub const DOCKER_MODES: &[(DockerMode, &str)] = &[
    (DockerMode::Off, "Off"),
    (DockerMode::OnDemand, "On demand"),
    (DockerMode::Always, "Always"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerMode {
    Off,
    OnDemand,
    Always,
}

/// One unit as `systemctl show -p Id,LoadState,UnitFileState,ActiveState,MemoryCurrent` sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unit {
    pub id: String,
    pub installed: bool,
    pub enabled: bool,
    pub masked: bool,
    pub running: bool,
    /// Bytes in use while running.
    pub memory: Option<u64>,
}

/// `systemctl show` blocks, one per unit.
pub fn parse_units(out: &str) -> Vec<Unit> {
    out.split("\n\n")
        .filter_map(|block| {
            let get = |k: &str| {
                block
                    .lines()
                    .find_map(|l| l.strip_prefix(&format!("{k}=")))
                    .unwrap_or_default()
            };
            let id = get("Id");
            (!id.is_empty()).then(|| Unit {
                id: id.to_string(),
                installed: get("LoadState") != "not-found",
                masked: get("LoadState") == "masked" || get("UnitFileState") == "masked",
                enabled: matches!(get("UnitFileState"), "enabled" | "enabled-runtime"),
                running: get("ActiveState") == "active",
                memory: get("MemoryCurrent").parse().ok().filter(|m| *m < u64::MAX),
            })
        })
        .collect()
}

fn show(user: bool, units: &[&str]) -> Vec<Unit> {
    let mut list = Vec::new();
    if user {
        list.push("--user".to_string());
    }
    list.extend(args(&[
        "show",
        "-p",
        "Id,LoadState,UnitFileState,ActiveState,MemoryCurrent",
    ]));
    list.extend(units.iter().map(|u| u.to_string()));
    parse_units(&system::run_blocking("systemctl", &list, None).unwrap_or_default())
}

/// The override that keeps a session D-Bus service from starting.
fn dbus_override(name: &str) -> PathBuf {
    home().join(format!(".local/share/dbus-1/services/{name}.service"))
}

/// Whether the system has the D-Bus service at all.
fn dbus_installed(name: &str) -> bool {
    ["/usr/share/dbus-1/services", "/usr/local/share/dbus-1/services"]
        .iter()
        .any(|dir| PathBuf::from(dir).join(format!("{name}.service")).exists())
}

/// A service's state on this machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub id: &'static str,
    pub on: bool,
    pub running: bool,
    pub memory: Option<u64>,
    pub docker: Option<DockerMode>,
}

fn docker_mode(units: &[Unit]) -> DockerMode {
    let enabled = |id: &str| units.iter().any(|u| u.id == id && u.enabled);
    if enabled("docker.service") {
        DockerMode::Always
    } else if enabled("docker.socket") {
        DockerMode::OnDemand
    } else {
        DockerMode::Off
    }
}

/// Every OPTIONAL service that is installed, with its state.
pub fn read() -> Vec<Reading> {
    OPTIONAL
        .iter()
        .filter_map(|o| match o.kind {
            Kind::System(units) | Kind::UserMasked(units) => {
                let user = matches!(o.kind, Kind::UserMasked(_));
                let found = show(user, units);
                let main = found.first().filter(|u| u.installed)?;
                let on = if user {
                    !main.masked
                } else {
                    found.iter().any(|u| u.enabled)
                };
                Some(Reading {
                    id: o.id,
                    on,
                    running: found.iter().any(|u| u.running),
                    memory: found.iter().filter_map(|u| u.memory).reduce(|a, b| a + b),
                    docker: None,
                })
            }
            Kind::Docker => {
                let found = show(false, DOCKER_UNITS);
                found.first().filter(|u| u.installed)?;
                let mode = docker_mode(&found);
                Some(Reading {
                    id: o.id,
                    on: mode != DockerMode::Off,
                    running: found.iter().any(|u| u.running && u.id != "docker.socket"),
                    memory: found.iter().filter_map(|u| u.memory).reduce(|a, b| a + b),
                    docker: Some(mode),
                })
            }
            Kind::DBus(name, process) => dbus_installed(name).then(|| Reading {
                id: o.id,
                on: !dbus_override(name).exists(),
                running: system::run_blocking("pgrep", &args(&["-x", process]), None).is_ok(),
                memory: None,
                docker: None,
            }),
        })
        .collect()
}

/// The systemctl calls that put Docker in `mode`.
pub fn docker_commands(mode: DockerMode) -> Vec<Vec<String>> {
    match mode {
        DockerMode::Off => vec![args(&[
            "disable",
            "--now",
            "docker.service",
            "docker.socket",
            "containerd.service",
        ])],
        DockerMode::OnDemand => vec![
            args(&["disable", "--now", "docker.service", "containerd.service"]),
            args(&["enable", "--now", "docker.socket"]),
        ],
        DockerMode::Always => vec![args(&["enable", "--now", "docker.socket", "docker.service"])],
    }
}

/// Turn a service on or off.
fn switch(o: &'static Optional, on: bool) -> Result<(), String> {
    let run = |list: Vec<String>| system::run_blocking("systemctl", &list, None).map(|_| ());
    match o.kind {
        Kind::System(units) => {
            let mut list = args(&[if on { "enable" } else { "disable" }, "--now"]);
            list.extend(units.iter().map(|u| u.to_string()));
            run(list)
        }
        Kind::UserMasked(units) => {
            let mut list = args(&["--user", if on { "unmask" } else { "mask" }]);
            if !on {
                list.push("--now".into());
            }
            list.extend(units.iter().map(|u| u.to_string()));
            run(list)?;
            if on {
                run(args(&["--user", "start", units[0]]))?;
            }
            Ok(())
        }
        Kind::DBus(name, process) => {
            let file = dbus_override(name);
            if on {
                std::fs::remove_file(&file).map_err(|e| format!("could not remove {}: {e}", file.display()))?;
            } else {
                if let Some(dir) = file.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                let text = format!(
                    "# Written by the settings app (Services > Optional services): keeps\n# {name} from starting. Delete it to allow it again.\n[D-BUS Service]\nName={name}\nExec=/bin/false\n"
                );
                std::fs::write(&file, text).map_err(|e| format!("could not write {}: {e}", file.display()))?;
            }
            // The session bus reads its service files again.
            system::run_blocking(
                "busctl",
                &args(&[
                    "--user",
                    "call",
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                    "ReloadConfig",
                ]),
                None,
            )?;
            if !on {
                // Not running is fine: pkill then has nothing to end.
                let _ = system::run_blocking("pkill", &args(&["-x", process]), None);
            }
            Ok(())
        }
        Kind::Docker => Err("Docker is switched by mode".into()),
    }
}

fn set_docker(mode: DockerMode) -> Result<(), String> {
    for list in docker_commands(mode) {
        system::run_blocking("systemctl", &list, None)?;
    }
    Ok(())
}

/// "12 MB" from bytes.
pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", (bytes + 512 * 1024) / (1024 * 1024))
}

#[derive(Default)]
pub struct State {
    readings: Option<Vec<Reading>>,
    busy: Option<&'static str>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Vec<Reading>),
    Switch(&'static str, bool),
    Docker(DockerMode),
    Done(Result<(), String>),
}

fn find(id: &str) -> Option<&'static Optional> {
    OPTIONAL.iter().find(|o| o.id == id)
}

impl State {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => return Task::perform(system::spawn(read), |r| Msg::Loaded(r.unwrap_or_default())),
            Msg::Loaded(r) => {
                // A reading started before a switch would show the old state.
                if self.busy.is_none() {
                    self.readings = Some(r);
                }
            }
            Msg::Switch(id, on) => {
                let Some(o) = find(id) else {
                    return Task::none();
                };
                self.busy = Some(id);
                self.error = None;
                return Task::perform(system::spawn(move || switch(o, on)), |r| {
                    Msg::Done(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::Docker(mode) => {
                self.busy = Some("docker");
                self.error = None;
                return Task::perform(system::spawn(move || set_docker(mode)), |r| {
                    Msg::Done(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::Done(r) => {
                self.busy = None;
                self.error = r.err().map(|e| system::polkit_error(&e));
                return self.update(Msg::Load);
            }
        }
        Task::none()
    }

    /// The rows of the Optional services section, or None when none of
    /// them is installed.
    pub fn rows(&self) -> Option<Vec<Element<'_, Msg>>> {
        let readings = match &self.readings {
            None => return Some(vec![ui::note("Looking…")]),
            Some(r) if r.is_empty() => return None,
            Some(r) => r,
        };
        let mut rows: Vec<Element<'_, Msg>> = Vec::new();
        if let Some(e) = &self.error {
            rows.push(ui::error(e));
        }
        for r in readings {
            let Some(o) = find(r.id) else { continue };
            rows.push(self.row(o, r));
        }
        Some(rows)
    }

    fn row<'a>(&'a self, o: &'static Optional, r: &Reading) -> Element<'a, Msg> {
        let busy = self.busy == Some(o.id);
        let idle = self.busy.is_none();
        let state = match (busy, r.running, r.memory) {
            (true, ..) => "Working…".to_string(),
            (_, true, Some(m)) => format!("Running, {}", megabytes(m)),
            (_, true, None) => "Running".to_string(),
            (_, false, _) => "Not running".to_string(),
        };
        let control = match r.docker {
            Some(mode) => ui::select(
                DOCKER_MODES
                    .iter()
                    .map(|(m, label)| (*label, *m == mode, idle.then_some(Msg::Docker(*m))))
                    .collect(),
                Length::Fixed(150.0),
            ),
            None => {
                let id = o.id;
                ui::switch(r.on, idle.then_some(move |on| Msg::Switch(id, on)))
            }
        };
        ui::item(o.glyph, o.label.into(), format!("{} · {state}", o.about), vec![control])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_unit_states() {
        let out = "Id=docker.service\nLoadState=loaded\nActiveState=active\nUnitFileState=enabled\nMemoryCurrent=147836928\n\nId=docker.socket\nLoadState=loaded\nActiveState=active\nUnitFileState=disabled\nMemoryCurrent=[not set]\n\nId=cups.path\nLoadState=not-found\nActiveState=inactive\nUnitFileState=\nMemoryCurrent=[not set]\n\nId=localsearch-3.service\nLoadState=masked\nActiveState=inactive\nUnitFileState=masked\nMemoryCurrent=18446744073709551615\n";
        let units = parse_units(out);
        assert_eq!(units.len(), 4);
        assert!(units[0].enabled && units[0].running && units[0].memory == Some(147836928));
        assert!(!units[1].enabled && units[1].memory.is_none());
        assert!(!units[2].installed);
        assert!(units[3].masked && units[3].memory.is_none());
        assert_eq!(docker_mode(&units), DockerMode::Always);
    }

    #[test]
    fn docker_modes_switch_the_right_units() {
        assert_eq!(docker_commands(DockerMode::OnDemand).len(), 2);
        assert!(docker_commands(DockerMode::OnDemand)[1].contains(&"docker.socket".to_string()));
        assert!(docker_commands(DockerMode::Off)[0].contains(&"containerd.service".to_string()));
        let socket_only = vec![
            Unit {
                id: "docker.socket".into(),
                enabled: true,
                ..Unit::default()
            },
            Unit {
                id: "docker.service".into(),
                ..Unit::default()
            },
        ];
        assert_eq!(docker_mode(&socket_only), DockerMode::OnDemand);
        assert_eq!(megabytes(147836928), "141 MB");
    }

    #[test]
    fn every_service_has_words() {
        for o in OPTIONAL {
            assert!(!o.label.is_empty() && !o.about.is_empty(), "{}", o.id);
        }
    }
}
