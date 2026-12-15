//! Whether a modifier is held on a real keyboard, read from the kernel (/dev/input/event*, readable by the `input`
//! group). A key typed while Super or Shift is still down from the shortcut that started dots-type would run the
//! compositor's bind for that combination, so typing waits for the modifiers to be let go.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// KEY_A: a device with it is a keyboard (not a power button or a lid switch).
const KEY_A: usize = 30;
/// Left and right Ctrl, Shift, Alt and Super, by Linux input code.
const MODIFIERS: [usize; 8] = [29, 97, 42, 54, 56, 100, 125, 126];
/// A key state mask covers every key code (KEY_MAX is 0x2ff).
const KEY_BYTES: usize = 96;
/// EVIOCGKEY(KEY_BYTES): _IOC(_IOC_READ, 'E', 0x18, KEY_BYTES).
const EVIOCGKEY: libc::c_ulong = (2 << 30) | ((KEY_BYTES as libc::c_ulong) << 16) | (0x45 << 8) | 0x18;
const POLL: Duration = Duration::from_millis(10);

/// Whether a device's key capability mask (sysfs `capabilities/key`: hex words, the lowest last) has letter keys.
fn has_letters(mask: &str) -> bool {
    mask.split_whitespace()
        .last()
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|word| word & (1 << KEY_A) != 0)
}

/// Whether a key state mask (a bit per key code, the lowest first) has a modifier down.
fn has_modifier(keys: &[u8; KEY_BYTES]) -> bool {
    MODIFIERS.iter().any(|code| keys[code / 8] & (1 << (code % 8)) != 0)
}

/// The keyboards' event devices, opened.
fn keyboards() -> Result<Vec<File>, String> {
    let entries = std::fs::read_dir("/sys/class/input").map_err(|e| format!("could not list the keyboards: {e}"))?;
    let paths: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .filter(|e| {
            std::fs::read_to_string(e.path().join("device/capabilities/key")).is_ok_and(|mask| has_letters(&mask))
        })
        .map(|e| PathBuf::from("/dev/input").join(e.file_name()))
        .collect();
    if paths.is_empty() {
        return Err("found no keyboard to read the modifiers from".to_string());
    }
    paths
        .iter()
        .map(|path| {
            File::open(path).map_err(|e| {
                format!(
                    "could not read {} (is the user in the input group?): {e}",
                    path.display()
                )
            })
        })
        .collect()
}

fn modifier_held(keyboard: &File) -> Result<bool, String> {
    let mut keys = [0u8; KEY_BYTES];
    // SAFETY: EVIOCGKEY writes at most KEY_BYTES bytes, the size of `keys`, and the descriptor is open.
    let result = unsafe { libc::ioctl(keyboard.as_raw_fd(), EVIOCGKEY, keys.as_mut_ptr()) };
    if result < 0 {
        return Err(format!(
            "could not read the key state: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(has_modifier(&keys))
}

/// Returns once no modifier is held on any keyboard; an error when one still is after `limit`.
pub fn wait_released(limit: Duration) -> Result<(), String> {
    let keyboards = keyboards()?;
    let started = Instant::now();
    loop {
        let mut held = false;
        for keyboard in &keyboards {
            held |= modifier_held(keyboard)?;
        }
        if !held {
            return Ok(());
        }
        if started.elapsed() >= limit {
            return Err("a modifier key is still held, so nothing was typed".to_string());
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_tell_keyboards_from_other_devices() {
        assert!(has_letters(
            "402000000 3803078f800d001 feffffdfffefffff fffffffffffffffe\n"
        ));
        assert!(!has_letters("10000000000000 0\n"));
        assert!(!has_letters(""));
    }

    #[test]
    fn should_see_a_held_modifier_and_no_other_key() {
        let mut keys = [0u8; KEY_BYTES];
        assert!(!has_modifier(&keys));
        keys[KEY_A / 8] |= 1 << (KEY_A % 8);
        assert!(!has_modifier(&keys));
        for code in MODIFIERS {
            let mut keys = [0u8; KEY_BYTES];
            keys[code / 8] |= 1 << (code % 8);
            assert!(has_modifier(&keys));
        }
    }
}
