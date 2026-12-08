//! Config watch, as the `dotwatch.sh` this daemon replaced did it: when a Hyprland config file is saved Hyprland
//! reloads it, when `hypridle.conf` is saved hypridle starts again, and a change of `gtk-3.0/gtk.css` is announced.
//! Each of the three at most once in two seconds, because an editor's save is several events.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use inotify::{EventMask, EventStream, Inotify, WatchDescriptor, WatchMask, Watches};

use tokio::process::Command;

use crate::notify::{Notification, Notifier, Urgency};
use crate::retry;
use crate::stream::next_item;

/// What a saved file asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    ReloadHyprland,
    RestartHypridle,
    AnnounceGtkCss,
}

/// What the file at `rel_path` (below the config folder, `/`-separated) asks for. The patterns are the ones of the
/// script's `case`, where `*` also matches slashes.
pub fn action_for(rel_path: &str) -> Option<Action> {
    let hyprland_config = rel_path
        .strip_prefix("hypr/hyprland")
        .is_some_and(|rest| rest.ends_with(".lua"));
    if hyprland_config || rel_path.starts_with("hypr/modules/") {
        Some(Action::ReloadHyprland)
    } else if rel_path == "hypr/hypridle.conf" {
        Some(Action::RestartHypridle)
    } else if rel_path == "gtk-3.0/gtk.css" {
        Some(Action::AnnounceGtkCss)
    } else {
        None
    }
}

/// The notification for a changed `gtk.css`.
pub fn gtk_notification() -> Notification {
    Notification {
        urgency: Urgency::Low,
        key: "dotwatch-gtk",
        icon: "preferences-desktop-theme".to_owned(),
        title: "GTK CSS updated",
        body: "Restart GTK apps to apply changes".to_owned(),
    }
}

/// The least time between two runs of the same action.
const COOLDOWN: Duration = Duration::from_secs(2);

/// Lets an action through at most once per [`COOLDOWN`]. A refused request does not start a new wait.
#[derive(Debug, Default)]
pub struct Cooldown {
    last: HashMap<Action, Instant>,
}

impl Cooldown {
    pub fn allow(&mut self, action: Action, now: Instant) -> bool {
        let due = self
            .last
            .get(&action)
            .is_none_or(|&last| now.saturating_duration_since(last) >= COOLDOWN);
        if due {
            self.last.insert(action, now);
        }
        due
    }
}

/// What counts as a change: a file saved, a file moved in (the way most editors save), a new entry.
const MASK: WatchMask = WatchMask::CLOSE_WRITE
    .union(WatchMask::MOVED_TO)
    .union(WatchMask::CREATE);

/// The folders of the config folder that hold files with an [`Action`], watched with everything below them.
pub const WATCHED: [&str; 2] = ["hypr", "gtk-3.0"];

/// Saved or moved-in files and new entries below the watched folders, as paths relative to the config folder.
pub struct Watcher {
    root: PathBuf,
    watches: Watches,
    folders: HashMap<WatchDescriptor, PathBuf>,
    events: EventStream<[u8; 4096]>,
}

impl Watcher {
    /// Watches `folders` below `root`, and the folders inside them. A folder that does not exist is skipped.
    pub fn new(root: &Path, folders: &[&str]) -> io::Result<Self> {
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        let events = inotify.into_event_stream([0; 4096])?;
        let mut watcher = Self {
            root: root.to_owned(),
            watches,
            folders: HashMap::new(),
            events,
        };
        for folder in folders {
            let path = root.join(folder);
            if path.is_dir() {
                watcher.watch_tree(&path);
            }
        }
        Ok(watcher)
    }

    /// Watches `folder` and every folder below it. A folder that cannot be watched or read is reported and left out,
    /// and the rest is watched all the same.
    fn watch_tree(&mut self, folder: &Path) {
        match self.watches.add(folder, MASK) {
            Ok(descriptor) => self.folders.insert(descriptor, folder.to_owned()),
            Err(error) => {
                eprintln!("dots-sessiond: not watching {}: {error}", folder.display());
                return;
            }
        };
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("dots-sessiond: cannot read {}: {error}", folder.display());
                return;
            }
        };
        for entry in entries {
            match entry.and_then(|entry| Ok((entry.file_type()?.is_dir(), entry.path()))) {
                Ok((true, path)) => self.watch_tree(&path),
                Ok((false, _)) => {}
                Err(error) => eprintln!("dots-sessiond: cannot read an entry of {}: {error}", folder.display()),
            }
        }
    }

    /// Waits for the next path that changed. An error when inotify stops.
    pub async fn next_path(&mut self) -> io::Result<String> {
        loop {
            let event = next_item(&mut self.events)
                .await
                .ok_or_else(|| io::Error::other("the inotify events ended"))??;
            if event.mask.contains(EventMask::IGNORED) {
                self.folders.remove(&event.wd);
                continue;
            }
            let (Some(folder), Some(name)) = (self.folders.get(&event.wd), event.name) else {
                continue;
            };
            let path = folder.join(name);
            if event.mask.contains(EventMask::ISDIR) {
                self.watch_tree(&path);
            }
            if let Ok(relative) = path.strip_prefix(&self.root) {
                return Ok(relative.to_string_lossy().into_owned());
            }
        }
    }
}

/// Runs a command to its end; one that cannot run or fails is reported.
async fn run(program: &str, args: &[&str]) {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .await;
    if !status.as_ref().is_ok_and(|status| status.success()) {
        let why = status.map_or_else(|error| error.to_string(), |status| status.to_string());
        eprintln!("dots-sessiond: {program} {} failed: {why}", args.join(" "));
    }
}

/// Starts hypridle again, as its own scope so that restarting this daemon does not stop it.
async fn restart_hypridle() {
    // pkill finds nothing to stop when hypridle is not running, which is no failure here.
    let _ = Command::new("pkill")
        .args(["-x", "hypridle"])
        .stdin(Stdio::null())
        .status()
        .await;
    let started = Command::new("systemd-run")
        .args(["--user", "--scope", "--quiet", "hypridle"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        Err(error) => eprintln!("dots-sessiond: cannot start hypridle: {error}"),
    }
}

async fn perform(action: Action, notifier: &Notifier) {
    match action {
        Action::ReloadHyprland => {
            println!("dots-sessiond: Hyprland config changed, reloading it");
            run("hyprctl", &["reload"]).await;
        }
        Action::RestartHypridle => {
            println!("dots-sessiond: hypridle.conf changed, restarting hypridle");
            restart_hypridle().await;
        }
        Action::AnnounceGtkCss => {
            println!("dots-sessiond: gtk.css changed");
            if let Err(error) = notifier.send(&gtk_notification()).await {
                eprintln!("dots-sessiond: could not show the gtk.css notification: {error}");
            }
        }
    }
}

/// Starts a watcher with `start` and hands each action that is due to `handle`, until inotify stops.
async fn follow<F>(start: impl FnOnce() -> io::Result<Watcher>, mut handle: impl FnMut(Action) -> F) -> io::Result<()>
where
    F: Future<Output = ()>,
{
    let mut watcher = start()?;
    let mut cooldown = Cooldown::default();
    loop {
        let path = watcher.next_path().await?;
        if let Some(action) = action_for(&path)
            && cooldown.allow(action, Instant::now())
        {
            handle(action).await;
        }
    }
}

/// Acts on saved config files, for ever: when inotify cannot be set up or stops, this waits and starts it again.
pub async fn watch(notifier: &Notifier, config_dir: &Path) -> Result<(), String> {
    retry::forever("config watch", retry::DELAY, || {
        follow(
            || Watcher::new(config_dir, &WATCHED),
            |action| perform(action, notifier),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::settings::testing::Store;

    #[test]
    fn hyprland_config_files_reload_hyprland() {
        for path in [
            "hypr/hyprland.lua",
            "hypr/hyprland-gui.lua",
            "hypr/modules/keys.lua",
            "hypr/modules/general.lua",
            "hypr/modules/sub/deeper.lua",
            "hypr/modules/notes.txt",
        ] {
            assert_eq!(action_for(path), Some(Action::ReloadHyprland), "path {path}");
        }
    }

    #[test]
    fn hypridle_conf_restarts_hypridle() {
        assert_eq!(action_for("hypr/hypridle.conf"), Some(Action::RestartHypridle));
    }

    #[test]
    fn gtk_css_is_announced() {
        assert_eq!(action_for("gtk-3.0/gtk.css"), Some(Action::AnnounceGtkCss));
    }

    #[test]
    fn other_files_ask_for_nothing() {
        for path in [
            "hypr/settings.lua",
            "hypr/settings.json",
            "hypr/hyprland",
            "hypr/hyprland.conf",
            "hypr/hyprland.lua~",
            "hypr/modules",
            "hypr/hypridle.conf.bak",
            "hypr/hyprqt6engine.conf",
            "gtk-3.0/settings.ini",
            "gtk-3.0/gtk.css.bak",
            "gtk-4.0/gtk.css",
            "quickshell/shell.qml",
            "scripts/restart.sh",
            "gtk.css",
            "",
        ] {
            assert_eq!(action_for(path), None, "path {path}");
        }
    }

    #[test]
    fn the_gtk_notification_is_a_low_one() {
        assert_eq!(
            gtk_notification(),
            Notification {
                urgency: Urgency::Low,
                key: "dotwatch-gtk",
                icon: "preferences-desktop-theme".to_owned(),
                title: "GTK CSS updated",
                body: "Restart GTK apps to apply changes".to_owned(),
            }
        );
    }

    #[test]
    fn the_first_request_gets_through() {
        let mut cooldown = Cooldown::default();
        assert!(cooldown.allow(Action::ReloadHyprland, Instant::now()));
    }

    #[test]
    fn a_second_request_within_two_seconds_is_refused() {
        let mut cooldown = Cooldown::default();
        let start = Instant::now();
        assert!(cooldown.allow(Action::ReloadHyprland, start));
        assert!(!cooldown.allow(Action::ReloadHyprland, start));
        assert!(!cooldown.allow(Action::ReloadHyprland, start + Duration::from_millis(1999)));
    }

    #[test]
    fn a_request_after_two_seconds_gets_through() {
        let mut cooldown = Cooldown::default();
        let start = Instant::now();
        assert!(cooldown.allow(Action::ReloadHyprland, start));
        assert!(cooldown.allow(Action::ReloadHyprland, start + Duration::from_secs(2)));
    }

    #[test]
    fn a_refused_request_does_not_start_a_new_wait() {
        let mut cooldown = Cooldown::default();
        let start = Instant::now();
        assert!(cooldown.allow(Action::ReloadHyprland, start));
        assert!(!cooldown.allow(Action::ReloadHyprland, start + Duration::from_millis(1900)));
        assert!(cooldown.allow(Action::ReloadHyprland, start + Duration::from_secs(2)));
    }

    #[test]
    fn each_action_has_its_own_wait() {
        let mut cooldown = Cooldown::default();
        let start = Instant::now();
        assert!(cooldown.allow(Action::ReloadHyprland, start));
        assert!(cooldown.allow(Action::RestartHypridle, start));
        assert!(cooldown.allow(Action::AnnounceGtkCss, start));
        assert!(!cooldown.allow(Action::RestartHypridle, start));
    }

    /// A config folder with `hypr/modules` and `gtk-3.0`, the way the dots lay it out.
    fn config() -> Store {
        let store = Store::new();
        fs::create_dir_all(store.0.join("hypr/modules")).unwrap();
        fs::create_dir_all(store.0.join("gtk-3.0")).unwrap();
        fs::create_dir_all(store.0.join("quickshell")).unwrap();
        store
    }

    async fn next(watcher: &mut Watcher) -> String {
        timeout(Duration::from_secs(2), watcher.next_path())
            .await
            .expect("an event comes")
            .expect("inotify works")
    }

    /// Waits until `expected` is reported; a file written gives two events for the same path.
    async fn reported(watcher: &mut Watcher, expected: &str) {
        timeout(Duration::from_secs(2), async {
            while watcher.next_path().await.expect("inotify works") != expected {}
        })
        .await
        .unwrap_or_else(|_| panic!("{expected} is reported"));
    }

    #[tokio::test]
    async fn a_file_saved_in_a_watched_folder_is_reported() {
        let config = config();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/hyprland.lua");
    }

    #[tokio::test]
    async fn a_file_saved_in_a_folder_below_is_reported() {
        let config = config();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(config.0.join("hypr/modules/keys.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/modules/keys.lua");
    }

    #[tokio::test]
    async fn a_file_moved_into_place_is_reported() {
        let config = config();
        fs::write(config.0.join("hypr/.hypridle.conf.tmp"), "x").unwrap();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::rename(
            config.0.join("hypr/.hypridle.conf.tmp"),
            config.0.join("hypr/hypridle.conf"),
        )
        .unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/hypridle.conf");
    }

    #[tokio::test]
    async fn a_folder_made_later_is_watched_too() {
        let config = config();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::create_dir(config.0.join("hypr/modules/extra")).unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/modules/extra");
        fs::write(config.0.join("hypr/modules/extra/more.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/modules/extra/more.lua");
    }

    #[tokio::test]
    async fn the_gtk_folder_is_watched() {
        let config = config();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(config.0.join("gtk-3.0/gtk.css"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "gtk-3.0/gtk.css");
    }

    #[tokio::test]
    async fn other_folders_are_not_watched() {
        let config = config();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(config.0.join("quickshell/shell.qml"), "x").unwrap();
        fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/hyprland.lua");
    }

    #[tokio::test]
    async fn a_folder_that_is_missing_is_skipped() {
        let config = config();
        fs::remove_dir_all(config.0.join("gtk-3.0")).unwrap();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/hyprland.lua");
    }

    /// A folder nobody may read, made readable again when dropped so that the test folder can be removed.
    struct Locked(PathBuf);

    impl Locked {
        /// `None` when this process can read it anyway (it runs as root), and the test has nothing to show.
        fn new(path: PathBuf) -> Option<Self> {
            fs::create_dir_all(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
            let locked = Self(path);
            fs::read_dir(&locked.0).is_err().then_some(locked)
        }
    }

    impl Drop for Locked {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    #[tokio::test]
    async fn a_folder_below_that_cannot_be_read_is_skipped_and_the_rest_watched() {
        let config = config();
        let Some(_locked) = Locked::new(config.0.join("hypr/modules/locked")) else {
            return;
        };
        fs::create_dir(config.0.join("hypr/modules/open")).unwrap();
        let mut watcher = Watcher::new(&config.0, &WATCHED).expect("an unreadable folder does not fail the tree");
        fs::write(config.0.join("hypr/modules/open/more.lua"), "x").unwrap();
        reported(&mut watcher, "hypr/modules/open/more.lua").await;
        fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
        reported(&mut watcher, "hypr/hyprland.lua").await;
    }

    #[tokio::test]
    async fn a_watched_folder_that_cannot_be_read_is_skipped_and_the_other_watched() {
        let config = config();
        let Some(_locked) = Locked::new(config.0.join("gtk-3.0")) else {
            return;
        };
        let mut watcher = Watcher::new(&config.0, &WATCHED).expect("an unreadable folder does not fail the watcher");
        fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/hyprland.lua");
    }

    #[tokio::test]
    async fn the_actions_that_are_due_reach_the_handler_once_per_burst() {
        let config = config();
        let seen = RefCell::new(Vec::new());
        let following = follow(
            || Watcher::new(&config.0, &WATCHED),
            |action| {
                seen.borrow_mut().push(action);
                async {}
            },
        );
        let writes = async {
            sleep(Duration::from_millis(50)).await;
            fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
            fs::write(config.0.join("hypr/modules/keys.lua"), "x").unwrap();
            fs::write(config.0.join("hypr/hypridle.conf"), "x").unwrap();
            fs::write(config.0.join("hypr/settings.lua"), "x").unwrap();
            sleep(Duration::from_millis(200)).await;
        };
        let (outcome, ()) = tokio::join!(timeout(Duration::from_millis(400), following), writes);
        assert!(outcome.is_err(), "following does not end");
        assert_eq!(*seen.borrow(), [Action::ReloadHyprland, Action::RestartHypridle]);
    }

    #[tokio::test]
    async fn a_watch_that_cannot_start_is_tried_again_and_the_task_does_not_end() {
        let config = config();
        let starts = Cell::new(0);
        let seen = RefCell::new(Vec::new());
        let watching = retry::forever("config watch", Duration::from_millis(10), || {
            follow(
                || {
                    starts.set(starts.get() + 1);
                    if starts.get() < 3 {
                        Err(io::Error::other("too many inotify instances"))
                    } else {
                        Watcher::new(&config.0, &WATCHED)
                    }
                },
                |action| {
                    seen.borrow_mut().push(action);
                    async {}
                },
            )
        });
        let writes = async {
            sleep(Duration::from_millis(150)).await;
            fs::write(config.0.join("hypr/hyprland.lua"), "x").unwrap();
            sleep(Duration::from_millis(150)).await;
        };
        let (outcome, ()) = tokio::join!(timeout(Duration::from_millis(500), watching), writes);
        assert!(outcome.is_err(), "the watch task does not end");
        assert_eq!(starts.get(), 3);
        assert_eq!(*seen.borrow(), [Action::ReloadHyprland]);
    }

    #[tokio::test]
    async fn a_watched_folder_may_be_a_symlink_to_the_real_one() {
        let config = Store::new();
        let real = Store::new();
        fs::create_dir_all(real.0.join("modules")).unwrap();
        std::os::unix::fs::symlink(&real.0, config.0.join("hypr")).unwrap();
        let mut watcher = Watcher::new(&config.0, &WATCHED).unwrap();
        fs::write(real.0.join("modules/keys.lua"), "x").unwrap();
        assert_eq!(next(&mut watcher).await, "hypr/modules/keys.lua");
    }
}
