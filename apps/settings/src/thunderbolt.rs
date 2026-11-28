//! Thunderbolt section of the Privacy panel: the devices bolt knows
//! (`boltctl list --all`), connected or remembered. A device bolt has not
//! allowed can be allowed once (`boltctl authorize`) or always (`boltctl
//! enroll --policy auto`, which remembers it); a remembered one can be
//! forgotten (`boltctl forget`). bolt asks for the administrator password
//! through polkit for each. Missing without a Thunderbolt controller.

use iced::{Element, Task};
use lucide_iced::bytes as ico;

use crate::style::Action;
use crate::system::{self, args};
use crate::ui;

/// Whether the machine has a Thunderbolt controller (a bolt domain).
pub fn has_controller() -> bool {
    std::fs::read_dir("/sys/bus/thunderbolt/devices").is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("domain"))
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Device {
    pub uuid: String,
    /// bolt's type: host (the controller itself) or peripheral.
    pub kind: String,
    pub name: String,
    pub vendor: String,
    /// bolt's status: disconnected, connecting, connected, authorizing,
    /// auth-error or authorized.
    pub status: String,
    /// In bolt's database: allowed whenever it is plugged in.
    pub stored: bool,
}

impl Device {
    /// Plugged in, and bolt has not allowed it.
    pub fn waiting(&self) -> bool {
        matches!(self.status.as_str(), "connected" | "auth-error")
    }

    fn title(&self) -> String {
        match (self.vendor.is_empty(), self.name.is_empty()) {
            (_, true) => "Thunderbolt device".into(),
            (true, false) => self.name.clone(),
            (false, false) => format!("{} {}", self.vendor, self.name),
        }
    }

    fn detail(&self) -> String {
        let state = match self.status.as_str() {
            "authorized" => "Connected",
            "connected" => "Connected, not allowed",
            "auth-error" => "Connected, could not be allowed",
            "connecting" | "authorizing" => "Connecting…",
            _ => "Not connected",
        };
        if self.stored {
            format!("{state} · always allowed")
        } else {
            state.to_string()
        }
    }
}

/// `boltctl list --all` (LC_ALL=C): a header line per device, then
/// `|- key: value` lines, with the policy nested under `stored`. The
/// machine's own controller is left out.
pub fn parse_list(out: &str) -> Vec<Device> {
    let mut devices: Vec<Device> = Vec::new();
    for line in out.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(field) = trimmed.strip_prefix("|- ").or_else(|| trimmed.strip_prefix("`- ")) else {
            devices.push(Device::default());
            continue;
        };
        let (Some(d), Some((key, value))) = (devices.last_mut(), field.split_once(':')) else {
            continue;
        };
        let value = value.trim().to_string();
        match key.trim() {
            "uuid" => d.uuid = value,
            "type" => d.kind = value,
            "name" => d.name = value,
            "vendor" => d.vendor = value,
            "status" => d.status = value,
            "stored" => d.stored = value != "no",
            _ => {}
        }
    }
    // The controller of this machine is listed too, as a host.
    devices.retain(|d| !d.uuid.is_empty() && d.kind != "host");
    devices
}

fn read() -> Result<Vec<Device>, String> {
    system::run_blocking("boltctl", &args(&["list", "--all"]), None).map(|out| parse_list(&out))
}

#[derive(Default)]
pub struct State {
    /// None until the first reading, and without a controller.
    devices: Option<Result<Vec<Device>, String>>,
    /// Device whose Forget was pressed once.
    confirming: Option<String>,
    /// Device an action runs for.
    busy: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Load,
    Loaded(Result<Vec<Device>, String>),
    Allow(String),
    AlwaysAllow(String),
    Forget(String),
    Done(Result<(), String>),
}

impl State {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn run(&mut self, uuid: String, list: Vec<String>) -> Task<Msg> {
        self.confirming = None;
        self.error = None;
        self.busy = Some(uuid);
        Task::perform(system::run("boltctl", list, None), |r| Msg::Done(r.map(|_| ())))
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Load => {
                if !has_controller() {
                    return Task::none();
                }
                return Task::perform(system::spawn(read), |r| {
                    Msg::Loaded(r.unwrap_or_else(|| Err("stopped unexpectedly".into())))
                });
            }
            Msg::Loaded(r) => self.devices = Some(r),
            Msg::Allow(uuid) => return self.run(uuid.clone(), args(&["authorize", &uuid])),
            Msg::AlwaysAllow(uuid) => {
                return self.run(uuid.clone(), args(&["enroll", "--policy", "auto", &uuid]));
            }
            Msg::Forget(uuid) => {
                if self.confirming.as_ref() != Some(&uuid) {
                    self.confirming = Some(uuid);
                    return Task::none();
                }
                return self.run(uuid.clone(), args(&["forget", &uuid]));
            }
            Msg::Done(r) => {
                self.busy = None;
                self.error = r.err().map(|e| system::polkit_error(&e));
                return self.update(Msg::Load);
            }
        }
        Task::none()
    }

    /// The rows of the Thunderbolt section, or None without a controller.
    pub fn rows(&self) -> Option<Vec<Element<'_, Msg>>> {
        let devices = match self.devices.as_ref()? {
            Ok(devices) => devices,
            Err(e) => return Some(vec![ui::note(format!("bolt is not available: {e}"))]),
        };
        if devices.is_empty() {
            return Some(vec![ui::note("No Thunderbolt devices")]);
        }
        let idle = self.busy.is_none();
        let rows = devices
            .iter()
            .map(|d| {
                let controls = if self.busy.as_ref() == Some(&d.uuid) {
                    vec![ui::note("Working…")]
                } else {
                    self.controls(d, idle)
                };
                ui::item(ico::ZAP, d.title(), d.detail(), controls)
            })
            .collect();
        Some(rows)
    }

    fn controls<'a>(&'a self, d: &'a Device, idle: bool) -> Vec<Element<'a, Msg>> {
        let mut controls = Vec::new();
        if d.stored {
            controls.push(ui::confirm_action(
                ico::TRASH,
                "Forget: ask again next time it is plugged in",
                self.confirming.as_ref() == Some(&d.uuid),
                idle.then(|| Msg::Forget(d.uuid.clone())),
            ));
        }
        if d.waiting() {
            controls.push(ui::button_group(vec![
                ("Allow once", idle.then(|| Msg::Allow(d.uuid.clone())), Action::Normal),
                (
                    "Always allow",
                    idle.then(|| Msg::AlwaysAllow(d.uuid.clone())),
                    Action::Primary,
                ),
            ]));
        } else if d.status == "authorized" && !d.stored {
            controls.push(ui::action(
                "Always allow",
                idle.then(|| Msg::AlwaysAllow(d.uuid.clone())),
                Action::Normal,
            ));
        }
        controls
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = " o Lenovo ThinkVision P49w-30 TBT4 monitor
   |- type:          peripheral
   |- name:          ThinkVision P49w-30 TBT4 monitor
   |- vendor:        Lenovo
   |- uuid:          af488780-0073-a908-ffff-ffffffffffff
   |- generation:    USB4
   |- status:        disconnected
   |- authorized:    Fri Oct 16 04:57:20 2026
   |- connected:     Fri Oct 16 04:57:20 2026
   `- stored:        Fri Jun 27 00:00:05 2025
      |- policy:     iommu
      `- key:        no

 * CalDigit TS4
   |- type:          peripheral
   |- name:          TS4
   |- vendor:        CalDigit
   |- uuid:          c1d2e3f4-0000-0000-ffff-ffffffffffff
   |- status:        connected
   `- stored:        no

 * INTEL Gen12
   |- type:          host
   |- name:          Gen12
   |- vendor:        INTEL
   |- uuid:          95e58780-20bb-4346-ffff-ffffffffffff
   |- status:        authorized
   `- stored:        no
";

    #[test]
    fn reads_the_device_list() {
        let devices = parse_list(LIST);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].uuid, "af488780-0073-a908-ffff-ffffffffffff");
        assert_eq!(devices[0].title(), "Lenovo ThinkVision P49w-30 TBT4 monitor");
        assert!(devices[0].stored && !devices[0].waiting());
        assert_eq!(devices[0].detail(), "Not connected · always allowed");
        assert_eq!(devices[1].status, "connected");
        assert!(!devices[1].stored && devices[1].waiting());
        assert_eq!(devices[1].detail(), "Connected, not allowed");
        assert!(parse_list("").is_empty());
    }
}
