//! The Wayland side: a virtual keyboard (`zwp_virtual_keyboard_v1`) that is given each segment's keymap and then
//! presses its keys. The compositor sends them to the focused window like those of a real keyboard.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::thread::sleep;
use std::time::{Duration, Instant};

use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;

use crate::keymap::Segment;

/// wl_keyboard's keymap_format.xkb_v1.
const KEYMAP_FORMAT_XKB_V1: u32 = 1;
const KEY_RELEASED: u32 = 0;
const KEY_PRESSED: u32 = 1;

#[derive(Default)]
struct State {
    manager: Option<ZwpVirtualKeyboardManagerV1>,
    seat: Option<WlSeat>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        {
            match interface.as_str() {
                "zwp_virtual_keyboard_manager_v1" => {
                    state.manager = Some(registry.bind(name, version.min(1), queue, ()));
                }
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(1), queue, ())),
                _ => {}
            }
        }
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);

/// The keymap as the file the compositor reads it from: NUL-terminated, in the runtime folder and already unlinked.
fn keymap_file(keymap: &str) -> Result<(File, u32), String> {
    let folder = std::env::var("XDG_RUNTIME_DIR").map_err(|_| "XDG_RUNTIME_DIR is not set".to_string())?;
    let path = format!("{folder}/dots-type-{}.keymap", std::process::id());
    let failed = |e: std::io::Error| format!("could not write the keymap to {path}: {e}");
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(failed)?;
    std::fs::remove_file(&path).map_err(failed)?;
    file.write_all(keymap.as_bytes()).map_err(failed)?;
    file.write_all(&[0]).map_err(failed)?;
    Ok((file, keymap.len() as u32 + 1))
}

fn sync(queue: &mut EventQueue<State>, state: &mut State) -> Result<(), String> {
    queue
        .roundtrip(state)
        .map(|_| ())
        .map_err(|e| format!("the compositor went away: {e}"))
}

/// Types the segments in turn, waiting `key_delay` after each press and each release.
pub fn type_segments(segments: &[Segment], key_delay: Duration) -> Result<(), String> {
    let connection = Connection::connect_to_env().map_err(|e| format!("no Wayland compositor: {e}"))?;
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let mut state = State::default();
    connection.display().get_registry(&handle, ());
    sync(&mut queue, &mut state)?;
    let (Some(manager), Some(seat)) = (state.manager.clone(), state.seat.clone()) else {
        return Err("the compositor has no virtual keyboard (zwp_virtual_keyboard_manager_v1)".to_string());
    };
    let keyboard = manager.create_virtual_keyboard(&seat, &handle, ());
    let started = Instant::now();
    let flush = |connection: &Connection| connection.flush().map_err(|e| format!("the compositor went away: {e}"));

    for segment in segments {
        let (file, size) = keymap_file(&segment.keymap)?;
        keyboard.keymap(KEYMAP_FORMAT_XKB_V1, file.as_fd(), size);
        // No modifier is down on this keyboard, whatever is held on the real one.
        keyboard.modifiers(0, 0, 0, 0);
        sync(&mut queue, &mut state)?;
        for &key in &segment.keys {
            for key_state in [KEY_PRESSED, KEY_RELEASED] {
                keyboard.key(started.elapsed().as_millis() as u32, key, key_state);
                flush(&connection)?;
                sleep(key_delay);
            }
        }
        // The compositor has read every key of this keymap before the next one replaces it.
        sync(&mut queue, &mut state)?;
    }
    keyboard.destroy();
    sync(&mut queue, &mut state)
}
