//! `dots-sessiond gamemode`: game mode, as `gamemode.sh` did it. It strips desktop effects, pins the performance power
//! profile, pauses background work (syncs, night light, Docker containers), holds an idle inhibitor and turns on
//! transparent huge pages, each as the settings app's Gaming panel says, and puts back only what it changed.
//!
//! State lives in `$XDG_RUNTIME_DIR/gamemode`: "off", or "on <previous profile>"; Quickshell (GameModeService.qml)
//! and the power watcher read it. What was paused is in `$XDG_RUNTIME_DIR/gamemode.paused`, one `key=value` per line.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::Command;
use zbus::Connection;

use crate::night;
use crate::notify::{Notification, Notifier, Urgency};
use crate::power::ProfileDaemon;
use crate::settings;
use crate::sync::{self, KINDS, Kind, quiet};

const GAME_PROFILE: &str = "performance";
/// The profile to go back to when the one before game mode is not known.
const FALLBACK_PROFILE: &str = "balanced";
const THP_FILE: &str = "/sys/kernel/mm/transparent_hugepage/enabled";
/// How long the "Game mode On/Off" notification stays.
const NOTIFY_MS: i32 = 2000;
const FERAL_WARNING_MS: i32 = 6000;
/// Hyprland settings while game mode is on; leaving runs `hyprctl reload`, which puts every module back.
const EFFECTS_OFF: &str = "hl.config({
    animations = { enabled = false },
    general = { gaps_in = 0, gaps_out = 0, border_size = 1 },
    decoration = { rounding = 0, blur = { enabled = false }, shadow = { enabled = false } },
})";
/// The first line of a `gamemode.ini` written here; it is only removed again when it has this line.
pub const FERAL_MARKER: &str = "; Written by dots-sessiond (dots). Remove this line to keep your own edits.";
/// The first line gamemode.sh wrote, so its files are replaced and removed too.
const SCRIPT_FERAL_MARKER: &str = "; Written by gamemode.sh (dots). Remove this line to keep your own edits.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Off,
    /// On, with the power profile from before.
    On(Option<String>),
}

impl State {
    pub fn parse(text: &str) -> Self {
        let mut words = text.lines().next().unwrap_or_default().split_whitespace();
        match words.next() {
            Some("on") => State::On(words.next().map(str::to_owned)),
            _ => State::Off,
        }
    }

    pub fn text(&self) -> String {
        match self {
            State::Off => "off\n".to_owned(),
            State::On(Some(profile)) => format!("on {profile}\n"),
            State::On(None) => "on\n".to_owned(),
        }
    }
}

/// What game mode paused, so that only that is resumed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paused {
    pub syncs: Vec<Kind>,
    pub night: bool,
    /// The idle inhibitor holder's process.
    pub inhibit: Option<u32>,
    pub docker: Vec<String>,
    /// The huge pages mode from before.
    pub thp: Option<String>,
}

impl Paused {
    pub fn parse(text: &str) -> Self {
        let mut paused = Paused::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match key {
                "night" => paused.night = value == "1",
                "inhibit" => paused.inhibit = value.parse().ok(),
                "docker" => paused.docker = value.split_whitespace().map(str::to_owned).collect(),
                "thp" if !value.is_empty() => paused.thp = Some(value.to_owned()),
                _ => {
                    if let Some(kind) = key.strip_prefix("sync_").and_then(Kind::parse)
                        && value == "1"
                    {
                        paused.syncs.push(kind);
                    }
                }
            }
        }
        paused
    }

    pub fn text(&self) -> String {
        let mut lines: Vec<String> = self
            .syncs
            .iter()
            .map(|kind| format!("sync_{}=1", kind.name()))
            .collect();
        if self.night {
            lines.push("night=1".to_owned());
        }
        if let Some(pid) = self.inhibit {
            lines.push(format!("inhibit={pid}"));
        }
        if !self.docker.is_empty() {
            lines.push(format!("docker={}", self.docker.join(" ")));
        }
        if let Some(mode) = &self.thp {
            lines.push(format!("thp={mode}"));
        }
        lines.iter().map(|line| format!("{line}\n")).collect()
    }
}

/// The active huge pages mode; the kernel brackets it: "always [madvise] never".
pub fn thp_mode(text: &str) -> Option<String> {
    let (_, rest) = text.split_once('[')?;
    let (mode, _) = rest.split_once(']')?;
    Some(mode.to_owned())
}

/// The `gamemode.ini` that makes Feral GameMode (games started with `gamemoderun`) turn game mode on and off.
pub fn feral_ini(program: &Path) -> String {
    let program = program.display();
    format!("{FERAL_MARKER}\n[custom]\nstart={program} gamemode on\nend={program} gamemode off\n")
}

pub fn written_by_us(ini: &str) -> bool {
    matches!(ini.lines().next(), Some(FERAL_MARKER | SCRIPT_FERAL_MARKER))
}

/// Whether process `pid` is a holder: `dots-sessiond hold`, or the Python helper an older game mode started.
fn is_holder(pid: u32) -> bool {
    let command = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let words: Vec<&[u8]> = command.split(|byte| *byte == 0).collect();
    let ours =
        words.first().is_some_and(|program| program.ends_with(b"dots-sessiond")) && words.get(1) == Some(&&b"hold"[..]);
    ours || std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name.starts_with("python3"))
}

/// The session game mode works in.
pub struct Game<'a> {
    pub system: &'a Connection,
    pub notifier: &'a Notifier,
    pub settings_dir: &'a Path,
    pub runtime_dir: &'a Path,
    pub home: &'a Path,
}

async fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

impl Game<'_> {
    fn state_file(&self) -> PathBuf {
        self.runtime_dir.join("gamemode")
    }

    fn paused_file(&self) -> PathBuf {
        self.runtime_dir.join("gamemode.paused")
    }

    fn scripts(&self) -> PathBuf {
        self.home.join(".config/scripts")
    }

    fn night(&self) -> night::Night<'_> {
        night::Night {
            notifier: self.notifier,
            settings_dir: self.settings_dir,
            hypr_dir: self.home.join(".config/hypr"),
        }
    }

    fn sync_paths(&self) -> sync::Paths {
        sync::Paths::of(self.home)
    }

    /// Whether game mode does `what` (a `gamemode-*` setting, on unless set to 0).
    fn does(&self, what: &str) -> bool {
        settings::read(self.settings_dir, &format!("gamemode-{what}")).as_deref() != Some("0")
    }

    pub fn state(&self) -> State {
        State::parse(&std::fs::read_to_string(self.state_file()).unwrap_or_default())
    }

    fn write_state(&self, state: &State) -> Result<(), String> {
        let file = self.state_file();
        let temporary = file.with_extension("tmp");
        std::fs::write(&temporary, state.text())
            .and_then(|()| std::fs::rename(&temporary, &file))
            .map_err(|error| format!("cannot write {}: {error}", file.display()))
    }

    async fn notify(&self, body: &str) {
        let notification = Notification {
            urgency: Urgency::Low,
            key: "gamemode".into(),
            icon: "input-gaming".to_owned(),
            title: "Game mode".into(),
            body: body.to_owned(),
        };
        if let Err(error) = self.notifier.send_for(&notification, NOTIFY_MS).await {
            eprintln!("dots-sessiond: could not show the game mode notification: {error}");
        }
    }

    async fn script(&self, script: &str, args: &[&str]) -> Option<String> {
        let path = self.scripts().join(script);
        let mut all = vec![path.to_str()?];
        all.extend_from_slice(args);
        output("bash", &all).await
    }

    /// Starts `dots-sessiond hold`, which keeps the session awake and outlives this command; its process id.
    fn hold_awake(&self) -> Option<u32> {
        let program = std::env::current_exe().ok()?;
        let child = std::process::Command::new(program)
            .args(["hold", "gamemode", "Game mode"])
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(child.id())
    }

    async fn pause(&self) -> Paused {
        let mut paused = Paused::default();
        let paths = self.sync_paths();
        if self.does("syncs") {
            for kind in KINDS {
                if sync::status(kind, &paths).await.unwrap_or(false) && sync::set(kind, false, &paths).await.is_ok() {
                    paused.syncs.push(kind);
                }
            }
            if !paused.syncs.is_empty() {
                sync::refresh_shell().await;
            }
            // OneDrive also syncs by hand: a running one ends, nothing to resume.
            self.script("onedrive-sync.sh", &["stop"]).await;
        }
        if self.does("night") && night::is_on() {
            self.night().off().await;
            paused.night = true;
        }
        if self.does("awake") {
            paused.inhibit = self.hold_awake();
        }
        if self.does("docker") && on_path("docker") {
            let running = output("docker", &["ps", "--filter", "status=running", "-q"])
                .await
                .unwrap_or_default();
            let ids: Vec<String> = running.split_whitespace().map(str::to_owned).collect();
            let mut args = vec!["pause"];
            args.extend(ids.iter().map(String::as_str));
            if !ids.is_empty() && quiet("docker", &args).await {
                paused.docker = ids;
            }
        }
        if self.does("hugepages") {
            let mode = std::fs::read_to_string(THP_FILE).ok().and_then(|text| thp_mode(&text));
            if let Some(mode) = mode.filter(|mode| mode != "always")
                && std::fs::write(THP_FILE, "always\n").is_ok()
            {
                paused.thp = Some(mode);
            }
        }
        paused
    }

    async fn resume(&self) {
        let paused = Paused::parse(&std::fs::read_to_string(self.paused_file()).unwrap_or_default());
        if let Some(mode) = &paused.thp {
            let _ = std::fs::write(THP_FILE, format!("{mode}\n"));
        }
        // Only a live holder, not a process that took over its id.
        if let Some(pid) = paused.inhibit
            && is_holder(pid)
        {
            quiet("kill", &[&pid.to_string()]).await;
        }
        let paths = self.sync_paths();
        for kind in &paused.syncs {
            if let Err(error) = sync::set(*kind, true, &paths).await {
                eprintln!("dots-sessiond: cannot resume the {} sync: {error}", kind.name());
            }
        }
        if !paused.syncs.is_empty() {
            sync::refresh_shell().await;
        }
        if paused.night
            && let Err(error) = self.night().on().await
        {
            eprintln!("dots-sessiond: cannot put the night light back: {error}");
        }
        if !paused.docker.is_empty() {
            let mut args = vec!["unpause"];
            args.extend(paused.docker.iter().map(String::as_str));
            quiet("docker", &args).await;
        }
        let _ = std::fs::remove_file(self.paused_file());
    }

    pub async fn on(&self) -> Result<(), String> {
        if self.state() != State::Off {
            return Ok(());
        }
        let profiles = ProfileDaemon::connect(self.system).await;
        let before = match &profiles {
            Ok(daemon) => daemon.active().await.ok(),
            Err(_) => None,
        };
        if self.does("effects") {
            quiet("hyprctl", &["eval", EFFECTS_OFF]).await;
        }
        if self.does("performance")
            && let Ok(daemon) = &profiles
            && let Err(error) = daemon.set_active(GAME_PROFILE).await
        {
            eprintln!("dots-sessiond: cannot switch to the {GAME_PROFILE} power profile: {error}");
        }
        let paused = self.pause().await;
        std::fs::write(self.paused_file(), paused.text())
            .map_err(|error| format!("cannot write {}: {error}", self.paused_file().display()))?;
        self.write_state(&State::On(Some(before.unwrap_or_else(|| FALLBACK_PROFILE.to_owned()))))?;
        self.notify("On").await;
        Ok(())
    }

    pub async fn off(&self) -> Result<(), String> {
        let State::On(before) = self.state() else { return Ok(()) };
        self.write_state(&State::Off)?;
        quiet("hyprctl", &["reload"]).await;
        let profile = before.unwrap_or_else(|| FALLBACK_PROFILE.to_owned());
        match ProfileDaemon::connect(self.system).await {
            Ok(daemon) => {
                if let Err(error) = daemon.set_active(&profile).await {
                    eprintln!("dots-sessiond: cannot put back the {profile} power profile: {error}");
                }
            }
            Err(error) => eprintln!("dots-sessiond: {error}"),
        }
        self.resume().await;
        self.notify("Off").await;
        Ok(())
    }

    pub async fn toggle(&self) -> Result<(), String> {
        match self.state() {
            State::Off => self.on().await,
            State::On(_) => self.off().await,
        }
    }

    /// Writes or removes `~/.config/gamemode.ini` as the `gamemode-feral` setting says.
    pub async fn feral(&self) -> Result<(), String> {
        let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| self.home.join(".config"), PathBuf::from);
        let ini = config.join("gamemode.ini");
        let existing = std::fs::read_to_string(&ini).ok();
        let ours = existing.as_deref().is_some_and(written_by_us);
        let wanted = settings::read(self.settings_dir, "gamemode-feral").as_deref() == Some("1");
        if wanted {
            if existing.is_some() && !ours {
                let notification = Notification {
                    urgency: Urgency::Normal,
                    key: "gamemode".into(),
                    icon: "input-gaming".to_owned(),
                    title: "Game mode".into(),
                    body: format!("{} already exists; add start/end under [custom] by hand", ini.display()),
                };
                let _ = self.notifier.send_for(&notification, FERAL_WARNING_MS).await;
                return Ok(());
            }
            let program = std::env::current_exe().map_err(|error| format!("cannot find this program: {error}"))?;
            std::fs::write(&ini, feral_ini(&program))
                .map_err(|error| format!("cannot write {}: {error}", ini.display()))
        } else if ours {
            std::fs::remove_file(&ini).map_err(|error| format!("cannot remove {}: {error}", ini.display()))
        } else {
            Ok(())
        }
    }
}

pub const USAGE: &str = "usage: dots-sessiond gamemode {toggle|on|off|status|feral}";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::Kind;

    #[test]
    fn the_state_file_says_on_and_the_profile_before() {
        assert_eq!(State::parse("on power-saver\n"), State::On(Some("power-saver".into())));
        assert_eq!(State::parse("on\n"), State::On(None));
        assert_eq!(State::parse("off\n"), State::Off);
        assert_eq!(State::parse(""), State::Off);
        assert_eq!(State::On(Some("balanced".into())).text(), "on balanced\n");
        assert_eq!(State::Off.text(), "off\n");
    }

    #[test]
    fn what_was_paused_survives_the_file() {
        let paused = Paused {
            syncs: vec![Kind::Immich, Kind::OneDrive],
            night: true,
            inhibit: Some(4242),
            docker: vec!["ab12".into(), "cd34".into()],
            thp: Some("madvise".into()),
        };
        let text = paused.text();
        assert_eq!(
            text,
            "sync_immich=1\nsync_onedrive=1\nnight=1\ninhibit=4242\ndocker=ab12 cd34\nthp=madvise\n"
        );
        assert_eq!(Paused::parse(&text), paused);
    }

    #[test]
    fn a_file_from_the_script_reads_the_same() {
        let paused = Paused::parse("sync_jellyfin=1\ninhibit=77\ndocker=\nnight=0\n");
        assert_eq!(paused.syncs, vec![Kind::Jellyfin]);
        assert_eq!(paused.inhibit, Some(77));
        assert!(paused.docker.is_empty());
        assert!(!paused.night);
    }

    #[test]
    fn the_huge_pages_mode_is_the_bracketed_one() {
        assert_eq!(thp_mode("always [madvise] never\n").as_deref(), Some("madvise"));
        assert_eq!(thp_mode("[always] madvise never").as_deref(), Some("always"));
        assert_eq!(thp_mode("nothing"), None);
    }

    #[test]
    fn the_feral_file_starts_and_ends_game_mode() {
        let ini = feral_ini(Path::new("/h/.local/bin/dots-sessiond"));
        assert!(ini.starts_with(FERAL_MARKER));
        assert!(ini.contains(
            "[custom]\nstart=/h/.local/bin/dots-sessiond gamemode on\nend=/h/.local/bin/dots-sessiond gamemode off\n"
        ));
    }

    #[test]
    fn feral_files_of_the_script_count_as_ours() {
        assert!(written_by_us(
            "; Written by gamemode.sh (dots). Remove this line to keep your own edits.\n[custom]\n"
        ));
        assert!(written_by_us(&feral_ini(Path::new("/x"))));
        assert!(!written_by_us("[general]\nrenice=10\n"));
    }
}
