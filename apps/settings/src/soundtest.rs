//! The Sound panel's testers. `speak` says each channel's name from its own
//! speaker, with the sound theme's voice clips ("front left", "front right")
//! played by `pw-play` on that channel alone. `listen` reads a microphone
//! with `pw-record` and reports how loud it hears.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{StreamExt, stream};

use crate::system;

/// PipeWire's channel positions and the sound theme's names for them.
const POSITIONS: &[(&str, &str)] = &[
    ("FL", "front-left"),
    ("FR", "front-right"),
    ("FC", "front-center"),
    ("RL", "rear-left"),
    ("RR", "rear-right"),
    ("RC", "rear-center"),
    ("SL", "side-left"),
    ("SR", "side-right"),
];

/// Samples per second the microphone is read at.
const LISTEN_RATE: usize = 16_000;
/// A level is reported for every this many samples (50 ms).
const LISTEN_CHUNK: usize = LISTEN_RATE / 20;
/// The quietest level the meter shows, in dB below full scale.
const FLOOR_DB: f32 = 60.0;

/// The freedesktop sound theme's folder, from XDG_DATA_DIRS.
fn theme_dir() -> Option<PathBuf> {
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    dirs.split(':')
        .map(|d| Path::new(d).join("sounds/freedesktop/stereo"))
        .find(|p| p.is_dir())
}

/// The clips to play for a device with `positions` ("FL", "FR"): each
/// position the theme has a clip for, with that clip.
pub fn clips(positions: &[String], theme: &Path) -> Vec<(String, PathBuf)> {
    positions
        .iter()
        .filter_map(|p| {
            let name = POSITIONS.iter().find(|(code, _)| code == p)?.1;
            let clip = theme.join(format!("audio-channel-{name}.oga"));
            clip.is_file().then(|| (p.clone(), clip))
        })
        .collect()
}

/// Whether the speaker test can run for a device with `positions`.
pub fn can_speak(positions: &[String]) -> bool {
    theme_dir().is_some_and(|t| !clips(positions, &t).is_empty())
}

/// Say each channel's name from its speaker on `sink`, one after another.
pub fn speak(sink: String, positions: Vec<String>) -> Task<Result<(), String>> {
    Task::perform(
        system::spawn(move || {
            let theme = theme_dir().ok_or("no sound theme found")?;
            for (position, clip) in clips(&positions, &theme) {
                let status = Command::new("pw-play")
                    .arg(format!("--target={sink}"))
                    .arg(format!("--channel-map={position}"))
                    .arg(&clip)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map_err(|e| format!("could not run pw-play: {e}"))?;
                if !status.success() {
                    return Err(format!("pw-play stopped at {position}"));
                }
            }
            Ok(())
        }),
        |r| r.unwrap_or_else(|| Err("stopped unexpectedly".into())),
    )
}

#[derive(Debug, Clone)]
pub enum Heard {
    /// pw-record runs with this process id.
    Started(u32),
    /// How loud, 0 (silence) to 1 (full scale).
    Level(f32),
    Ended(Result<(), String>),
}

/// How loud a run of 16-bit samples is, on the meter's scale: the peak in
/// dB, FLOOR_DB below full scale at 0.
pub fn level(samples: &[u8]) -> f32 {
    let peak = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b).unsigned_abs())
        .max()
        .unwrap_or(0);
    if peak == 0 {
        return 0.0;
    }
    let db = 20.0 * (f32::from(peak) / 32768.0).log10();
    ((db + FLOOR_DB) / FLOOR_DB).clamp(0.0, 1.0)
}

/// Listen to `source` until the process is stopped (kill its id). The
/// microphone opens when the task first runs, not when it is made.
pub fn listen(source: String) -> Task<Heard> {
    let heard = stream::once(async move {
        let (tx, rx) = mpsc::unbounded();
        std::thread::spawn(move || record(&source, &tx));
        rx
    })
    .flatten();
    Task::run(heard, |h| h)
}

fn record(source: &str, tx: &mpsc::UnboundedSender<Heard>) {
    let child = Command::new("pw-record")
        .arg(format!("--target={source}"))
        .arg(format!("--rate={LISTEN_RATE}"))
        .args(["--channels=1", "--format=s16", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.unbounded_send(Heard::Ended(Err(format!("could not run pw-record: {e}"))));
            return;
        }
    };
    let _ = tx.unbounded_send(Heard::Started(child.id()));
    if let Some(mut out) = child.stdout.take() {
        let mut chunk = vec![0u8; LISTEN_CHUNK * 2];
        while out.read_exact(&mut chunk).is_ok() {
            if tx.unbounded_send(Heard::Level(level(&chunk))).is_err() {
                let _ = child.kill();
                break;
            }
        }
    }
    let _ = child.wait();
    let _ = tx.unbounded_send(Heard::Ended(Ok(())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_level_in_decibels() {
        let samples = |value: i16| value.to_le_bytes().repeat(8);
        assert_eq!(level(&samples(0)), 0.0);
        assert_eq!(level(&samples(i16::MIN)), 1.0);
        // Half of full scale is 6 dB down: 54 of the meter's 60.
        let half = level(&samples(16384));
        assert!((half - (FLOOR_DB - 20.0 * 2f32.log10()) / FLOOR_DB).abs() < 1e-3);
        // A negative peak counts the same as a positive one.
        assert_eq!(level(&samples(-16384)), half);
    }

    #[test]
    fn picks_a_clip_per_channel() {
        let theme = std::env::temp_dir().join(format!("dots-sound-theme-{}", std::process::id()));
        std::fs::create_dir_all(&theme).unwrap();
        for name in ["front-left", "front-right"] {
            std::fs::write(theme.join(format!("audio-channel-{name}.oga")), b"").unwrap();
        }
        let positions: Vec<String> = ["FL", "FR", "LFE"].map(String::from).to_vec();
        let found: Vec<String> = clips(&positions, &theme).into_iter().map(|(p, _)| p).collect();
        // LFE has no clip; the others play in the device's order.
        assert_eq!(found, ["FL", "FR"]);
        let _ = std::fs::remove_dir_all(theme);
    }
}
