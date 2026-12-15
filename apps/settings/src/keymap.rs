//! The keyboard map (Keyboard › Keyboard map): the laptop keyboard drawn key by key, labelled with what the current
//! layout types (xkb.rs), each key marked when something is bound to it. This file holds the model: the physical rows,
//! which binds belong to a key, and the actions a bare key can be given.

use crate::hypr::KeyAction;
use crate::shortcuts::Bind;

use std::collections::BTreeSet;

use dots_icons::bytes as ico;

/// A modifier that changes what the other keys type or do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mod {
    Super,
    Ctrl,
    Alt,
    Shift,
    /// Changes what keys type, never part of a bind.
    AltGr,
}

/// The modifier a key is, if any.
pub fn mod_of(code: u32) -> Option<Mod> {
    match code {
        125 | 126 => Some(Mod::Super),
        29 | 97 => Some(Mod::Ctrl),
        56 => Some(Mod::Alt),
        42 | 54 => Some(Mod::Shift),
        100 => Some(Mod::AltGr),
        _ => None,
    }
}

/// The modifiers of a combo, as Hyprland names them ("SUPER + SHIFT + S").
pub fn combo_mods(combo: &str) -> BTreeSet<Mod> {
    let mut parts: Vec<&str> = combo.split('+').map(str::trim).collect();
    parts.pop();
    parts
        .into_iter()
        .filter_map(|part| match part.to_uppercase().as_str() {
            "SUPER" => Some(Mod::Super),
            "CTRL" | "CONTROL" => Some(Mod::Ctrl),
            "ALT" => Some(Mod::Alt),
            "SHIFT" => Some(Mod::Shift),
            _ => None,
        })
        .collect()
}

/// The combo for a key with modifiers, as Hyprland writes it ("SUPER + SHIFT + K"); AltGr is left out.
pub fn combo_with(mods: &BTreeSet<Mod>, key: &str) -> String {
    let mut parts: Vec<&str> = mods
        .iter()
        .filter_map(|m| match m {
            Mod::Super => Some("SUPER"),
            Mod::Ctrl => Some("CTRL"),
            Mod::Alt => Some("ALT"),
            Mod::Shift => Some("SHIFT"),
            Mod::AltGr => None,
        })
        .collect();
    parts.push(key);
    parts.join(" + ")
}

/// Whether a key may be bound with these modifiers: binding with none, Shift alone or AltGr would take the key away
/// from typing (Shift alone and AltGr only change what a key types).
pub fn bindable_with(mods: &BTreeSet<Mod>) -> bool {
    !mods.contains(&Mod::AltGr)
        && (mods.is_empty() || mods.iter().any(|m| matches!(m, Mod::Super | Mod::Ctrl | Mod::Alt)))
}

/// The binds on a key with exactly these modifiers (AltGr aside).
pub fn binds_with<'a>(binds: &'a [Bind], name: &str, code: u32, mods: &BTreeSet<Mod>) -> Vec<&'a Bind> {
    let wanted: BTreeSet<Mod> = mods.iter().copied().filter(|m| *m != Mod::AltGr).collect();
    binds_on(binds, name, code)
        .into_iter()
        .filter(|b| combo_mods(&b.combo) == wanted)
        .collect()
}

/// What a key does on the Fn layer, as printed on the key: an icon, words, and the keysym the key sends (what a bind
/// on it is written with).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FnKey {
    pub icon: crate::ui::Icon,
    pub label: &'static str,
    pub keysym: &'static str,
}

const fn fn_key(icon: crate::ui::Icon, label: &'static str, keysym: &'static str) -> Option<FnKey> {
    Some(FnKey { icon, label, keysym })
}

/// The Fn layer of the Dell Latitude 7640, from its manual (Keyboard shortcuts): the F-row's media keys and the
/// other Fn combinations (Pause on B, Scroll Lock on S, SysRq on R, Menu on Ctrl, Page Up/Down and Home/End on the
/// arrows). F7 has none. A key with an empty keysym is handled inside the laptop and cannot be bound.
pub fn fn_layer(code: u32) -> Option<FnKey> {
    match code {
        59 => fn_key(ico::VOLUME_X, "Mute", "XF86AudioMute"),
        60 => fn_key(ico::VOLUME_1, "Volume down", "XF86AudioLowerVolume"),
        61 => fn_key(ico::VOLUME_2, "Volume up", "XF86AudioRaiseVolume"),
        62 => fn_key(ico::SKIP_BACK, "Previous track", "XF86AudioPrev"),
        63 => fn_key(ico::PLAY, "Play / pause", "XF86AudioPlay"),
        64 => fn_key(ico::SKIP_FORWARD, "Next track", "XF86AudioNext"),
        66 => fn_key(ico::MONITOR, "External display", "XF86Display"),
        67 => fn_key(ico::SEARCH, "Search", "XF86Search"),
        68 => fn_key(ico::KEYBOARD, "Keyboard light", "XF86KbdLightOnOff"),
        87 => fn_key(ico::SUN_DIM, "Brightness down", "XF86MonBrightnessDown"),
        88 => fn_key(ico::SUN, "Brightness up", "XF86MonBrightnessUp"),
        99 => fn_key(ico::WIFI, "Wireless on/off", "XF86WLAN"),
        110 => fn_key(ico::BED, "Sleep", "XF86Sleep"),
        48 => fn_key(ico::PAUSE, "Pause / Break", "Pause"),
        31 => fn_key(ico::SCROLL_TEXT, "Scroll Lock", "Scroll_Lock"),
        19 => fn_key(ico::TERMINAL, "System request", "Sys_Req"),
        // The status light is switched inside the laptop: nothing reaches the computer.
        35 => fn_key(ico::LIGHTBULB, "Status light", ""),
        29 => fn_key(ico::MENU, "Menu", "Menu"),
        103 => fn_key(ico::CHEVRONS_UP, "Page up", "Prior"),
        108 => fn_key(ico::CHEVRONS_DOWN, "Page down", "Next"),
        105 => fn_key(ico::ARROW_LEFT_TO_LINE, "Home", "Home"),
        106 => fn_key(ico::ARROW_RIGHT_TO_LINE, "End", "End"),
        _ => None,
    }
}

/// The key under an Fn combination, from the code the combination sends: Fn+F5 sends KEY_PLAYPAUSE (164), which is
/// F5 (63) on the drawing. Fn+R (SysRq) is left out: it sends the code of the Print Screen key itself.
pub fn fn_origin(sent: u32) -> Option<u32> {
    let key = match sent {
        113 => 59,       // KEY_MUTE: F1
        114 => 60,       // KEY_VOLUMEDOWN: F2
        115 => 61,       // KEY_VOLUMEUP: F3
        165 => 62,       // KEY_PREVIOUSSONG: F4
        164 => 63,       // KEY_PLAYPAUSE: F5
        163 => 64,       // KEY_NEXTSONG: F6
        227 => 66,       // KEY_SWITCHVIDEOMODE: F8
        217 => 67,       // KEY_SEARCH: F9
        228 => 68,       // KEY_KBDILLUMTOGGLE: F10
        224 => 87,       // KEY_BRIGHTNESSDOWN: F11
        225 => 88,       // KEY_BRIGHTNESSUP: F12
        238 | 247 => 99, // KEY_WLAN, KEY_RFKILL: Print Screen
        142 => 110,      // KEY_SLEEP: Insert
        119 => 48,       // KEY_PAUSE: B
        70 => 31,        // KEY_SCROLLLOCK: S
        127 => 29,       // KEY_COMPOSE (Menu): Ctrl
        104 => 103,      // KEY_PAGEUP: Up
        109 => 108,      // KEY_PAGEDOWN: Down
        102 => 105,      // KEY_HOME: Left
        107 => 106,      // KEY_END: Right
        _ => return None,
    };
    Some(key)
}

/// What sits at one place on the keyboard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cap {
    /// A key with its Linux input code.
    Key(u32),
    /// Fn: it never reaches the computer.
    Fn,
    /// The lower half of the tall ISO Enter.
    EnterTail,
    /// Up above Down in one column.
    UpDown(u32, u32),
}

/// A cap and its width in key units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub cap: Cap,
    pub width: f32,
}

const fn key(code: u32, width: f32) -> Place {
    Place {
        cap: Cap::Key(code),
        width,
    }
}

/// Every row is this many units wide.
pub const ROW_UNITS: f32 = 15.0;
/// The function row's keys share the width evenly.
const F_KEY: f32 = ROW_UNITS / 16.0;

/// A 14-inch laptop keyboard, ISO: Esc, F1 to F12, Print Screen, Insert, Delete on the function row; the arrows in the
/// bottom row. Codes are Linux input codes (linux/input-event-codes.h).
pub const ROWS: [&[Place]; 6] = [
    &[
        key(1, F_KEY),
        key(59, F_KEY),
        key(60, F_KEY),
        key(61, F_KEY),
        key(62, F_KEY),
        key(63, F_KEY),
        key(64, F_KEY),
        key(65, F_KEY),
        key(66, F_KEY),
        key(67, F_KEY),
        key(68, F_KEY),
        key(87, F_KEY),
        key(88, F_KEY),
        key(99, F_KEY),
        key(110, F_KEY),
        key(111, F_KEY),
    ],
    &[
        key(41, 1.0),
        key(2, 1.0),
        key(3, 1.0),
        key(4, 1.0),
        key(5, 1.0),
        key(6, 1.0),
        key(7, 1.0),
        key(8, 1.0),
        key(9, 1.0),
        key(10, 1.0),
        key(11, 1.0),
        key(12, 1.0),
        key(13, 1.0),
        key(14, 2.0),
    ],
    &[
        key(15, 1.5),
        key(16, 1.0),
        key(17, 1.0),
        key(18, 1.0),
        key(19, 1.0),
        key(20, 1.0),
        key(21, 1.0),
        key(22, 1.0),
        key(23, 1.0),
        key(24, 1.0),
        key(25, 1.0),
        key(26, 1.0),
        key(27, 1.0),
        key(28, 1.5),
    ],
    &[
        key(58, 1.75),
        key(30, 1.0),
        key(31, 1.0),
        key(32, 1.0),
        key(33, 1.0),
        key(34, 1.0),
        key(35, 1.0),
        key(36, 1.0),
        key(37, 1.0),
        key(38, 1.0),
        key(39, 1.0),
        key(40, 1.0),
        key(43, 1.0),
        Place {
            cap: Cap::EnterTail,
            width: 1.25,
        },
    ],
    &[
        key(42, 1.25),
        key(86, 1.0),
        key(44, 1.0),
        key(45, 1.0),
        key(46, 1.0),
        key(47, 1.0),
        key(48, 1.0),
        key(49, 1.0),
        key(50, 1.0),
        key(51, 1.0),
        key(52, 1.0),
        key(53, 1.0),
        key(54, 2.75),
    ],
    &[
        key(29, 1.25),
        Place {
            cap: Cap::Fn,
            width: 1.0,
        },
        key(125, 1.0),
        key(56, 1.0),
        key(57, 5.75),
        key(100, 1.0),
        key(97, 1.0),
        key(105, 1.0),
        Place {
            cap: Cap::UpDown(103, 108),
            width: 1.0,
        },
        key(106, 1.0),
    ],
];

/// Every key code on the keyboard.
pub fn codes() -> Vec<u32> {
    ROWS.iter()
        .flat_map(|row| row.iter())
        .flat_map(|place| match place.cap {
            Cap::Key(code) => vec![code],
            Cap::UpDown(up, down) => vec![up, down],
            Cap::Fn | Cap::EnterTail => vec![],
        })
        .collect()
}

/// The Linux input code of a key as iced reports it (by its physical place), for lighting up pressed keys.
pub fn code_of(physical: iced::keyboard::key::Code) -> Option<u32> {
    use iced::keyboard::key::Code as C;
    let code = match physical {
        C::Escape => 1,
        C::F1 => 59,
        C::F2 => 60,
        C::F3 => 61,
        C::F4 => 62,
        C::F5 => 63,
        C::F6 => 64,
        C::F7 => 65,
        C::F8 => 66,
        C::F9 => 67,
        C::F10 => 68,
        C::F11 => 87,
        C::F12 => 88,
        C::PrintScreen => 99,
        C::Insert => 110,
        C::Delete => 111,
        C::Backquote => 41,
        C::Digit1 => 2,
        C::Digit2 => 3,
        C::Digit3 => 4,
        C::Digit4 => 5,
        C::Digit5 => 6,
        C::Digit6 => 7,
        C::Digit7 => 8,
        C::Digit8 => 9,
        C::Digit9 => 10,
        C::Digit0 => 11,
        C::Minus => 12,
        C::Equal => 13,
        C::Backspace => 14,
        C::Tab => 15,
        C::KeyQ => 16,
        C::KeyW => 17,
        C::KeyE => 18,
        C::KeyR => 19,
        C::KeyT => 20,
        C::KeyY => 21,
        C::KeyU => 22,
        C::KeyI => 23,
        C::KeyO => 24,
        C::KeyP => 25,
        C::BracketLeft => 26,
        C::BracketRight => 27,
        C::Enter => 28,
        C::CapsLock => 58,
        C::KeyA => 30,
        C::KeyS => 31,
        C::KeyD => 32,
        C::KeyF => 33,
        C::KeyG => 34,
        C::KeyH => 35,
        C::KeyJ => 36,
        C::KeyK => 37,
        C::KeyL => 38,
        C::Semicolon => 39,
        C::Quote => 40,
        C::Backslash => 43,
        C::ShiftLeft => 42,
        C::IntlBackslash => 86,
        C::KeyZ => 44,
        C::KeyX => 45,
        C::KeyC => 46,
        C::KeyV => 47,
        C::KeyB => 48,
        C::KeyN => 49,
        C::KeyM => 50,
        C::Comma => 51,
        C::Period => 52,
        C::Slash => 53,
        C::ShiftRight => 54,
        C::ControlLeft => 29,
        C::SuperLeft => 125,
        C::AltLeft => 56,
        C::Space => 57,
        C::AltRight => 100,
        C::ControlRight => 97,
        C::ArrowLeft => 105,
        C::ArrowUp => 103,
        C::ArrowDown => 108,
        C::ArrowRight => 106,
        _ => return None,
    };
    Some(code)
}

/// The key of a combo: "SUPER + SHIFT + S" is "S".
pub fn key_of(combo: &str) -> &str {
    combo.rsplit('+').next().unwrap_or(combo).trim()
}

/// Whether a combo has modifiers.
pub fn has_mods(combo: &str) -> bool {
    combo.contains('+')
}

/// Whether a bind is on the key that types keysym `name` and has Linux input code `code`: Hyprland binds by keysym
/// name (letters in any case) or by keycode (`code:NN`, the xkb keycode).
pub fn on_key(bind: &Bind, name: &str, code: u32) -> bool {
    let key = key_of(&bind.combo);
    match key.strip_prefix("code:") {
        Some(keycode) => keycode.parse::<u32>().is_ok_and(|keycode| keycode == code + 8),
        None => !name.is_empty() && key.eq_ignore_ascii_case(name),
    }
}

/// The binds on a key, the bare key first.
pub fn binds_on<'a>(binds: &'a [Bind], name: &str, code: u32) -> Vec<&'a Bind> {
    let mut on: Vec<&Bind> = binds.iter().filter(|b| b.editable && on_key(b, name, code)).collect();
    on.sort_by_key(|b| (has_mods(&b.combo), b.combo.clone()));
    on
}

/// What a bare key can be given: the actions of the media, volume, brightness and capture binds and the night light,
/// each once, named by its bind's description, with that bind's locked and repeat flags.
pub fn actions(binds: &[Bind]) -> Vec<(String, KeyAction)> {
    let mut out: Vec<(String, KeyAction)> = Vec::new();
    let wanted =
        |b: &Bind| matches!(b.category, "audio" | "brightness" | "capture") || b.action.contains("dots-sessiond night");
    for bind in binds.iter().filter(|b| b.editable && wanted(b)) {
        if out.iter().any(|(_, a)| a.action == bind.action) {
            continue;
        }
        let label = if bind.description.is_empty() {
            key_of(&bind.combo).to_owned()
        } else {
            bind.description.clone()
        };
        out.push((
            label,
            KeyAction {
                action: bind.action.clone(),
                locked: bind.locked,
                repeating: bind.repeating,
            },
        ));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_are_read_from_combos_and_keys() {
        assert_eq!(
            combo_mods("SUPER + SHIFT + S"),
            BTreeSet::from([Mod::Super, Mod::Shift])
        );
        assert!(combo_mods("F8").is_empty());
        assert_eq!(mod_of(54), Some(Mod::Shift));
        assert_eq!(mod_of(100), Some(Mod::AltGr));
        assert_eq!(mod_of(30), None);
    }

    #[test]
    fn binds_with_matches_the_exact_modifiers() {
        let binds = vec![
            bind("SUPER + S", "a", "apps"),
            bind("SUPER + SHIFT + S", "b", "capture"),
            bind("S", "c", "apps"),
        ];
        let only_super = BTreeSet::from([Mod::Super]);
        let found: Vec<&str> = binds_with(&binds, "s", 31, &only_super)
            .iter()
            .map(|b| b.combo.as_str())
            .collect();
        assert_eq!(found, ["SUPER + S"]);
        // AltGr is not part of a bind.
        let with_altgr = BTreeSet::from([Mod::Super, Mod::AltGr]);
        assert_eq!(binds_with(&binds, "s", 31, &with_altgr).len(), 1);
        assert_eq!(binds_with(&binds, "s", 31, &BTreeSet::new()).len(), 1);
    }

    #[test]
    fn combos_are_written_like_hyprland() {
        assert_eq!(
            combo_with(&BTreeSet::from([Mod::Shift, Mod::Super]), "K"),
            "SUPER + SHIFT + K"
        );
        assert_eq!(combo_with(&BTreeSet::new(), "F8"), "F8");
        assert_eq!(combo_with(&BTreeSet::from([Mod::AltGr, Mod::Ctrl]), "A"), "CTRL + A");
        assert!(same_combo_ok("SUPER + SHIFT + K"));
    }

    fn same_combo_ok(combo: &str) -> bool {
        crate::hypr::valid_combo(combo) && combo_mods(combo).len() == 2
    }

    #[test]
    fn typing_layers_are_not_bindable() {
        assert!(bindable_with(&BTreeSet::new()));
        assert!(bindable_with(&BTreeSet::from([Mod::Super])));
        assert!(bindable_with(&BTreeSet::from([Mod::Ctrl, Mod::Shift])));
        assert!(!bindable_with(&BTreeSet::from([Mod::Shift])));
        assert!(!bindable_with(&BTreeSet::from([Mod::AltGr])));
        assert!(!bindable_with(&BTreeSet::from([Mod::Super, Mod::AltGr])));
    }

    #[test]
    fn fn_combinations_land_on_their_key() {
        assert_eq!(fn_origin(164), Some(63));
        assert_eq!(fn_origin(104), Some(103));
        assert_eq!(fn_origin(30), None);
        // Every key an Fn combination lands on is on the Fn layer and on the keyboard.
        for sent in 0..300 {
            if let Some(key) = fn_origin(sent) {
                assert!(fn_layer(key).is_some(), "{sent} lands on {key}, not on the Fn layer");
                assert!(codes().contains(&key), "{key} is not on the keyboard");
            }
        }
    }

    #[test]
    fn the_fn_layer_follows_the_manual() {
        assert_eq!(fn_layer(63).map(|k| k.keysym), Some("XF86AudioPlay"));
        assert_eq!(fn_layer(59).map(|k| k.label), Some("Mute"));
        assert!(fn_layer(65).is_none());
        assert!(fn_layer(30).is_none());
        assert_eq!(fn_layer(103).map(|k| k.keysym), Some("Prior"));
        assert_eq!(fn_layer(48).map(|k| k.keysym), Some("Pause"));
        assert_eq!(fn_layer(35).map(|k| k.keysym), Some(""));
    }

    #[test]
    fn every_row_is_as_wide_as_the_others() {
        for (i, row) in ROWS.iter().enumerate() {
            let width: f32 = row.iter().map(|p| p.width).sum();
            assert!((width - ROW_UNITS).abs() < 0.01, "row {i} is {width} units");
        }
    }

    #[test]
    fn each_key_is_on_the_keyboard_once() {
        let mut all = codes();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    fn bind(combo: &str, action: &str, category: &'static str) -> Bind {
        Bind {
            combo: combo.into(),
            description: format!("does {action}"),
            action: action.into(),
            category,
            editable: true,
            ..Bind::default()
        }
    }

    #[test]
    fn binds_land_on_their_key() {
        let binds = vec![
            bind("SUPER + S", "a", "apps"),
            bind("S", "b", "apps"),
            bind("F8", "c", "audio"),
            bind("code:38", "d", "other"),
        ];
        let on_s: Vec<&str> = binds_on(&binds, "s", 31).iter().map(|b| b.combo.as_str()).collect();
        assert_eq!(on_s, ["S", "SUPER + S"]);
        assert_eq!(binds_on(&binds, "F8", 66).len(), 1);
        // code:38 is xkb keycode 38, Linux input code 30 (A).
        assert_eq!(binds_on(&binds, "a", 30).len(), 1);
        assert!(binds_on(&binds, "", 0).is_empty());
    }

    #[test]
    fn actions_come_once_from_media_and_capture_binds() {
        let mut volume = bind("XF86AudioRaiseVolume", "hl.dsp.exec_cmd(\"up\")", "audio");
        volume.repeating = true;
        let binds = vec![
            volume,
            bind("SUPER + SHIFT + S", "hl.dsp.global(\"shot\")", "capture"),
            bind("Print", "hl.dsp.global(\"shot\")", "capture"),
            bind("SUPER + Q", "hl.dsp.window.close()", "window"),
            bind(
                "SUPER + CTRL + N",
                "hl.dsp.exec_cmd(\"~/.local/bin/dots-sessiond night toggle\")",
                "other",
            ),
        ];
        let list = actions(&binds);
        assert_eq!(list.len(), 3);
        assert!(list.iter().any(|(_, a)| a.action.contains("up") && a.repeating));
        assert!(!list.iter().any(|(_, a)| a.action.contains("close")));
    }
}
