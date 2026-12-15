//! Key presses read straight from the keyboards (/dev/input/event*, readable by the `input` group), for the keyboard
//! map while its page is open: unlike the app's own key events these include the keys Hyprland takes for its binds
//! (Print, Super combos, media keys) and the codes Fn combinations send. Nothing is kept or logged; each press only marks its key on the drawing. The
//! devices are read, never grabbed, so the keys still work as usual.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream, StreamExt};

/// struct input_event on 64-bit Linux: a timeval (16 bytes), then type, code (u16 each) and value (i32).
const EVENT_SIZE: usize = 24;
const EV_KEY: u16 = 1;
/// KEY_A: a device with it is a keyboard (not a power button or a lid switch).
const KEY_A: u32 = 30;

/// A key going down (true) or up, by Linux input code; `None` for anything else (repeats included).
pub fn parse(event: &[u8; EVENT_SIZE]) -> Option<(u32, bool)> {
    let kind = u16::from_ne_bytes([event[16], event[17]]);
    let code = u16::from_ne_bytes([event[18], event[19]]);
    let value = i32::from_ne_bytes([event[20], event[21], event[22], event[23]]);
    (kind == EV_KEY && value <= 1).then_some((u32::from(code), value == 1))
}

/// Whether a device's key capability mask (sysfs `capabilities/key`: hex words, the lowest last) has letter keys.
pub fn has_letters(mask: &str) -> bool {
    mask.split_whitespace()
        .last()
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|word| word & (1 << KEY_A) != 0)
}

/// The keyboards' event devices.
fn keyboards() -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .filter(|e| {
            std::fs::read_to_string(e.path().join("device/capabilities/key")).is_ok_and(|mask| has_letters(&mask))
        })
        .map(|e| Path::new("/dev/input").join(e.file_name()))
        .collect()
}

/// Key presses from every keyboard, for as long as the stream is kept. Each device is read on its own thread; a thread
/// ends at the first press after the stream is dropped.
pub fn presses() -> impl Stream<Item = (u32, bool)> {
    iced::stream::channel(64, async |mut output: mpsc::Sender<(u32, bool)>| {
        let (sender, mut receiver) = mpsc::unbounded();
        for path in keyboards() {
            let sender = sender.clone();
            std::thread::spawn(move || {
                let Ok(mut device) = File::open(&path) else { return };
                let mut event = [0u8; EVENT_SIZE];
                while device.read_exact(&mut event).is_ok() {
                    if let Some(key) = parse(&event)
                        && sender.unbounded_send(key).is_err()
                    {
                        return;
                    }
                }
            });
        }
        drop(sender);
        while let Some(key) = receiver.next().await {
            if output.send(key).await.is_err() {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: u16, code: u16, value: i32) -> [u8; EVENT_SIZE] {
        let mut bytes = [0u8; EVENT_SIZE];
        bytes[16..18].copy_from_slice(&kind.to_ne_bytes());
        bytes[18..20].copy_from_slice(&code.to_ne_bytes());
        bytes[20..24].copy_from_slice(&value.to_ne_bytes());
        bytes
    }

    #[test]
    fn key_downs_and_ups_are_read() {
        assert_eq!(parse(&event(EV_KEY, 66, 1)), Some((66, true)));
        assert_eq!(parse(&event(EV_KEY, 66, 0)), Some((66, false)));
    }

    #[test]
    fn repeats_and_other_events_are_not_keys() {
        assert_eq!(parse(&event(EV_KEY, 66, 2)), None);
        assert_eq!(parse(&event(0, 0, 0)), None);
        assert_eq!(parse(&event(4, 4, 30)), None);
    }

    #[test]
    fn a_keyboard_has_letter_keys() {
        // KEY_A (30) is bit 30 of the first word of the key capability mask.
        assert!(has_letters("0 0 0 0 0 0 0 0 0 fffffffe"));
        assert!(!has_letters("0"));
        assert!(!has_letters(""));
    }
}
