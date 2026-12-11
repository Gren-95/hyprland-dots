//! `dots-sessiond watch-dir <dir>`: prints the name of each file written or moved into `dir`, one per line (what
//! `inotifywait -m -e close_write,moved_to --format %f` printed for Quickshell's settings store). Creates `dir` first.
//! Ends when nobody reads the output any more.

use std::io::Write;
use std::path::Path;

use inotify::{Inotify, WatchMask};

pub const USAGE: &str = "usage: dots-sessiond watch-dir <dir>";

pub fn run(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let mut inotify = Inotify::init().map_err(|error| format!("inotify: {error}"))?;
    inotify
        .watches()
        .add(dir, WatchMask::CLOSE_WRITE | WatchMask::MOVED_TO)
        .map_err(|error| format!("cannot watch {}: {error}", dir.display()))?;
    let mut buffer = [0; 4096];
    let mut out = std::io::stdout().lock();
    loop {
        let events = inotify
            .read_events_blocking(&mut buffer)
            .map_err(|error| format!("inotify: {error}"))?;
        for event in events {
            if let Some(name) = event.name {
                // A closed pipe (the reader ended) ends this too.
                if writeln!(out, "{}", name.to_string_lossy())
                    .and_then(|()| out.flush())
                    .is_err()
                {
                    return Ok(());
                }
            }
        }
    }
}
