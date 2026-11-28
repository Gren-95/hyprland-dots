//! Timeshift for the Snapshots section (snapshots.rs): reading `timeshift
//! --list`, its settings file and the devices it can keep snapshots on. The
//! settings file is readable by everyone and written as root; listing,
//! creating, deleting and restoring run as root through pkexec.

use serde_json::Value as Json;

use crate::system::{self, args};

/// Timeshift's settings.
pub const CONFIG: &str = "/etc/timeshift/timeshift.json";

/// Whether Timeshift is installed.
pub fn installed() -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("timeshift").is_file()))
}

/// A snapshot: its name (the date) and the tags and comment it was made with.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub name: String,
    pub tags: String,
    pub description: String,
}

impl Snapshot {
    /// "2026-11-20 14:02" from "2026-11-20_14-02-07".
    pub fn when(&self) -> String {
        let (date, time) = self.name.split_once('_').unwrap_or((&self.name, ""));
        let hm: Vec<&str> = time.split('-').take(2).collect();
        if hm.len() == 2 {
            format!("{date} {}", hm.join(":"))
        } else {
            date.to_string()
        }
    }

    /// The tags in words: "daily, on demand".
    pub fn tag_words(&self) -> String {
        self.tags.chars().filter_map(tag_label).collect::<Vec<_>>().join(", ")
    }
}

/// Timeshift's one-letter tags.
pub fn tag_label(tag: char) -> Option<&'static str> {
    Some(match tag {
        'O' => "on demand",
        'B' => "at boot",
        'H' => "hourly",
        'D' => "daily",
        'W' => "weekly",
        'M' => "monthly",
        _ => return None,
    })
}

/// What `timeshift --list` says: the snapshots and the device's state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub snapshots: Vec<Snapshot>,
    /// "/dev/nvme0n1p5"
    pub device: String,
    /// "47.3 GB"
    pub free: String,
}

/// `timeshift --list`: a header ("Device : /dev/…", "5 snapshots, 47.3 GB
/// free"), then rows like "0    >  2026-11-10_12-00-01  D  pre-update".
pub fn parse_listing(out: &str) -> Listing {
    let mut listing = Listing {
        snapshots: parse_snapshots(out),
        ..Listing::default()
    };
    for line in out.lines() {
        let line = line.trim();
        if let Some(device) = line
            .strip_prefix("Device")
            .and_then(|r| r.trim_start().strip_prefix(':'))
        {
            listing.device = device.trim().to_string();
        } else if let Some((_, free)) = line
            .split_once(" snapshots, ")
            .or_else(|| line.split_once(" snapshot, "))
            && let Some(free) = free.strip_suffix(" free")
        {
            listing.free = free.trim().to_string();
        }
    }
    listing
}

/// The snapshot rows of `timeshift --list`.
pub fn parse_snapshots(out: &str) -> Vec<Snapshot> {
    out.lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace().peekable();
            words.next()?.parse::<u32>().ok()?;
            if words.peek() == Some(&">") {
                words.next();
            }
            let name = words.next()?.to_string();
            if !name.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let rest: Vec<&str> = words.collect();
            let (tags, description) = match rest.first() {
                Some(t) if t.chars().all(|c| "ODWMHB".contains(c)) => (t.to_string(), rest[1..].join(" ")),
                _ => (String::new(), rest.join(" ")),
            };
            Some(Snapshot {
                name,
                tags,
                description,
            })
        })
        .collect()
}

/// How often Timeshift takes snapshots on its own: (level, label).
pub const LEVELS: &[(&str, &str)] = &[
    ("boot", "At boot"),
    ("hourly", "Hourly"),
    ("daily", "Daily"),
    ("weekly", "Weekly"),
    ("monthly", "Monthly"),
];

/// Timeshift's settings file, kept whole so a write changes only what the
/// app shows. Timeshift stores every value as a string ("true", "5").
#[derive(Debug, Clone, PartialEq)]
pub struct Config(Json);

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let json: Json = serde_json::from_str(text).map_err(|e| format!("Timeshift's settings are not valid: {e}"))?;
        if json.is_object() {
            Ok(Config(json))
        } else {
            Err("Timeshift's settings are not valid".into())
        }
    }

    fn text(&self, key: &str) -> &str {
        self.0.get(key).and_then(Json::as_str).unwrap_or("")
    }

    fn put(&mut self, key: &str, value: String) {
        if let Some(map) = self.0.as_object_mut() {
            map.insert(key.to_string(), Json::String(value));
        }
    }

    pub fn scheduled(&self, level: &str) -> bool {
        self.text(&format!("schedule_{level}")) == "true"
    }

    pub fn set_scheduled(&mut self, level: &str, on: bool) {
        self.put(&format!("schedule_{level}"), on.to_string());
    }

    /// How many snapshots of a level are kept.
    pub fn count(&self, level: &str) -> u32 {
        self.text(&format!("count_{level}")).parse().unwrap_or(0)
    }

    pub fn set_count(&mut self, level: &str, count: u32) {
        self.put(&format!("count_{level}"), count.to_string());
    }

    pub fn btrfs(&self) -> bool {
        self.text("btrfs_mode") == "true"
    }

    pub fn set_btrfs(&mut self, on: bool) {
        self.put("btrfs_mode", on.to_string());
    }

    pub fn device(&self) -> &str {
        self.text("backup_device_uuid")
    }

    pub fn set_device(&mut self, uuid: &str) {
        self.put("backup_device_uuid", uuid.to_string());
    }

    /// "Daily, keep 5 · Weekly, keep 3", or "Off".
    pub fn schedule_summary(&self) -> String {
        let on: Vec<String> = LEVELS
            .iter()
            .filter(|(level, _)| self.scheduled(level))
            .map(|(level, label)| format!("{label}, keep {}", self.count(level)))
            .collect();
        if on.is_empty() {
            "Only on demand".into()
        } else {
            on.join(" · ")
        }
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(&self.0).unwrap_or_default()
    }
}

pub fn read_config() -> Result<Config, String> {
    let text = std::fs::read_to_string(CONFIG).map_err(|e| format!("Could not read {CONFIG}: {e}"))?;
    Config::parse(&text)
}

/// A filesystem Timeshift could keep snapshots on.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub uuid: String,
    pub path: String,
    pub fstype: String,
    pub size: String,
    pub label: String,
    /// Free space while mounted, else empty.
    pub free: String,
}

impl Device {
    /// "nvme0n1p5 · btrfs · 459.8G, 355.1G free"
    pub fn describe(&self) -> String {
        let name = self.path.trim_start_matches("/dev/");
        let mut text = if self.label.is_empty() {
            name.to_string()
        } else {
            format!("{name} ({})", self.label)
        };
        text.push_str(&format!(" · {} · {}", self.fstype, self.size));
        if !self.free.is_empty() {
            text.push_str(&format!(", {} free", self.free));
        }
        text
    }
}

/// Filesystems Timeshift can use: btrfs in Btrfs mode, a Linux filesystem
/// in rsync mode.
const RSYNC_FS: &[&str] = &["ext4", "ext3", "ext2", "xfs", "btrfs", "f2fs", "jfs", "reiserfs"];

/// `lsblk -J`: every filesystem with a UUID.
pub fn parse_devices(json: &str) -> Vec<Device> {
    fn walk(node: &Json, out: &mut Vec<Device>) {
        let field = |k: &str| node.get(k).and_then(Json::as_str).unwrap_or("").to_string();
        if !field("uuid").is_empty() && !field("fstype").is_empty() {
            out.push(Device {
                uuid: field("uuid"),
                path: field("path"),
                fstype: field("fstype"),
                size: field("size"),
                label: field("label"),
                free: field("fsavail"),
            });
        }
        for child in node.get("children").and_then(Json::as_array).into_iter().flatten() {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    if let Ok(json) = serde_json::from_str::<Json>(json) {
        for dev in json.get("blockdevices").and_then(Json::as_array).into_iter().flatten() {
            walk(dev, &mut out);
        }
    }
    out
}

/// The devices for a mode.
pub fn usable(devices: &[Device], btrfs: bool) -> Vec<Device> {
    devices
        .iter()
        .filter(|d| {
            if btrfs {
                d.fstype == "btrfs"
            } else {
                RSYNC_FS.contains(&d.fstype.as_str())
            }
        })
        .cloned()
        .collect()
}

pub fn read_devices() -> Vec<Device> {
    system::run_blocking(
        "lsblk",
        &args(&["-J", "-o", "PATH,UUID,FSTYPE,SIZE,LABEL,FSAVAIL"]),
        None,
    )
    .map(|out| parse_devices(&out))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "Mounted '/dev/nvme0n1p5' at '/run/timeshift/4242/backup'
Device : /dev/nvme0n1p5
UUID   : 91431abd-70fb-41eb-8500-e659cbfa7d44
Path   : /run/timeshift/4242/backup
Mode   : BTRFS
Status : OK
2 snapshots, 355.1 GB free

Num     Name                 Tags  Description
------------------------------------------------------------------------------
0    >  2026-11-10_12-00-01  D     pre-update
1    >  2026-11-20_14-02-07  O
";

    #[test]
    fn reads_the_listing() {
        let l = parse_listing(LIST);
        assert_eq!(l.device, "/dev/nvme0n1p5");
        assert_eq!(l.free, "355.1 GB");
        assert_eq!(l.snapshots.len(), 2);
        assert_eq!(l.snapshots[0].description, "pre-update");
        assert_eq!(l.snapshots[0].when(), "2026-11-10 12:00");
        assert_eq!(l.snapshots[0].tag_words(), "daily");
        assert_eq!(l.snapshots[1].tags, "O");
        assert_eq!(l.snapshots[1].description, "");
    }

    #[test]
    fn edits_the_settings_keeping_the_rest() {
        let mut c =
            Config::parse(r#"{"btrfs_mode": "true", "schedule_daily": "true", "count_daily": "5", "exclude": []}"#)
                .unwrap();
        assert!(c.btrfs() && c.scheduled("daily") && !c.scheduled("weekly"));
        assert_eq!(c.schedule_summary(), "Daily, keep 5");
        c.set_scheduled("weekly", true);
        c.set_count("weekly", 3);
        c.set_btrfs(false);
        let again = Config::parse(&c.to_text()).unwrap();
        assert!(again.scheduled("weekly") && !again.btrfs());
        assert_eq!(again.count("weekly"), 3);
        assert!(again.to_text().contains("\"exclude\""));
        assert!(Config::parse("[]").is_err());
    }

    #[test]
    fn lists_usable_devices() {
        let json = r#"{"blockdevices": [{"path": "/dev/nvme0n1", "uuid": null, "fstype": null, "children": [
            {"path": "/dev/nvme0n1p1", "uuid": "a", "fstype": "vfat", "size": "600M", "label": null, "fsavail": "515M"},
            {"path": "/dev/nvme0n1p4", "uuid": "b", "fstype": "ext4", "size": "1.4T", "label": "DATA", "fsavail": "636.9G"},
            {"path": "/dev/nvme0n1p5", "uuid": "c", "fstype": "btrfs", "size": "459.8G", "label": null, "fsavail": "355.1G"}]}]}"#;
        let all = parse_devices(json);
        assert_eq!(all.len(), 3);
        assert_eq!(usable(&all, true).len(), 1);
        assert_eq!(usable(&all, false).len(), 2);
        assert_eq!(all[1].describe(), "nvme0n1p4 (DATA) · ext4 · 1.4T, 636.9G free");
    }
}
