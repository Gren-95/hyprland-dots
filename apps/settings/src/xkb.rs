//! What each key types in a keyboard layout, for the keyboard map: the keymap is compiled with libxkbcommon (loaded at
//! run time through xkbcommon-dl, the library Hyprland itself uses), and each key's symbols at the plain, Shift and
//! AltGr levels are turned into short labels. Keys are named by their Linux input code (KEY_A is 30).

use std::collections::HashMap;
use std::ffi::{CString, c_char};

use xkbcommon_dl::{
    XkbCommon, xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags, xkb_keysym_t, xkb_rule_names, xkbcommon_option,
};

/// Linux input codes are xkb keycodes minus this.
const EVDEV_OFFSET: u32 = 8;
/// The levels the map shows: plain, Shift and AltGr (the third level in the layouts that have one).
const LEVELS: u32 = 3;

/// What a key types and how a key bind names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Labels {
    pub base: String,
    pub shift: String,
    pub altgr: String,
    /// The plain level's keysym name ("a", "F8", "Return"), which Hyprland binds by.
    pub name: String,
}

/// Short names for keysyms that type nothing (or a control character).
const NAMES: &[(&str, &str)] = &[
    ("Return", "Enter"),
    ("BackSpace", "Backspace"),
    ("Tab", "Tab"),
    ("ISO_Left_Tab", "Tab"),
    ("Escape", "Esc"),
    ("space", ""),
    ("Caps_Lock", "Caps Lock"),
    ("Shift_L", "Shift"),
    ("Shift_R", "Shift"),
    ("Control_L", "Ctrl"),
    ("Control_R", "Ctrl"),
    ("Alt_L", "Alt"),
    ("Alt_R", "Alt"),
    ("ISO_Level3_Shift", "AltGr"),
    ("Super_L", "Super"),
    ("Super_R", "Super"),
    ("Menu", "Menu"),
    ("Print", "PrtSc"),
    ("Sys_Req", "SysRq"),
    ("Delete", "Del"),
    ("Insert", "Ins"),
    ("Home", "Home"),
    ("End", "End"),
    ("Prior", "PgUp"),
    ("Next", "PgDn"),
    ("Left", "←"),
    ("Right", "→"),
    ("Up", "↑"),
    ("Down", "↓"),
    ("Num_Lock", "Num Lock"),
    ("Scroll_Lock", "Scroll Lock"),
    ("Pause", "Pause"),
];

/// Dead keys (in layouts that have them) show the accent they put on the next letter.
const DEAD: &[(&str, &str)] = &[
    ("acute", "´"),
    ("grave", "`"),
    ("diaeresis", "¨"),
    ("tilde", "~"),
    ("circumflex", "^"),
    ("caron", "ˇ"),
    ("cedilla", "¸"),
    ("abovering", "˚"),
    ("breve", "˘"),
    ("macron", "¯"),
    ("ogonek", "˛"),
    ("doubleacute", "˝"),
    ("abovedot", "˙"),
];

/// The label for a keysym: its own short name, else the text it types, else its name.
pub fn display(name: &str, text: &str) -> String {
    if let Some((_, short)) = NAMES.iter().find(|(keysym, _)| *keysym == name) {
        return (*short).to_owned();
    }
    if let Some(accent) = name.strip_prefix("dead_") {
        return DEAD
            .iter()
            .find(|(dead, _)| *dead == accent)
            .map_or(accent, |(_, mark)| mark)
            .to_owned();
    }
    let printable = !text.is_empty() && !text.chars().any(char::is_control);
    if printable { text.to_owned() } else { name.to_owned() }
}

/// A keysym's name and the text it types.
fn keysym(xkb: &XkbCommon, sym: xkb_keysym_t) -> (String, String) {
    let mut buffer = [0 as c_char; 64];
    // SAFETY: the buffers are the sizes given, and libxkbcommon writes a NUL-terminated string into each.
    let read = |len: i32, buffer: &[c_char; 64]| {
        if len <= 0 {
            return String::new();
        }
        let bytes: Vec<u8> = buffer.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let name_len = unsafe { (xkb.xkb_keysym_get_name)(sym, buffer.as_mut_ptr(), buffer.len()) };
    let name = read(name_len, &buffer);
    let mut text_buffer = [0 as c_char; 64];
    let text_len = unsafe { (xkb.xkb_keysym_to_utf8)(sym, text_buffer.as_mut_ptr(), text_buffer.len()) };
    (name, read(text_len, &text_buffer))
}

/// The first keysym at a level of a key, if any.
fn sym_at(xkb: &XkbCommon, keymap: *mut xkb_keymap, keycode: u32, level: u32) -> Option<xkb_keysym_t> {
    let mut syms: *const xkb_keysym_t = std::ptr::null();
    // SAFETY: keymap is a live keymap; libxkbcommon points syms at its own array of the returned length.
    let count = unsafe { (xkb.xkb_keymap_key_get_syms_by_level)(keymap, keycode, 0, level, &mut syms) };
    (count > 0 && !syms.is_null()).then(|| unsafe { *syms })
}

/// Labels for the keys `codes` (Linux input codes) in `layout` and `variant`; `None` when libxkbcommon cannot be loaded
/// or the layout does not compile.
pub fn labels(layout: &str, variant: &str, codes: &[u32]) -> Option<HashMap<u32, Labels>> {
    let xkb = xkbcommon_option()?;
    let rules = CString::new("evdev").ok()?;
    let model = CString::new("pc105").ok()?;
    let layout = CString::new(layout).ok()?;
    let variant = CString::new(variant).ok()?;
    let options = CString::new("").ok()?;
    let names = xkb_rule_names {
        rules: rules.as_ptr(),
        model: model.as_ptr(),
        layout: layout.as_ptr(),
        variant: variant.as_ptr(),
        options: options.as_ptr(),
    };
    // SAFETY: the context and keymap are created and freed here only, and every string outlives the call that reads it.
    unsafe {
        let context = (xkb.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
        if context.is_null() {
            return None;
        }
        let keymap =
            (xkb.xkb_keymap_new_from_names)(context, &names, xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS);
        if keymap.is_null() {
            (xkb.xkb_context_unref)(context);
            return None;
        }
        let mut out = HashMap::new();
        for &code in codes {
            let keycode = code + EVDEV_OFFSET;
            let mut levels = (0..LEVELS).map(|level| sym_at(xkb, keymap, keycode, level).map(|sym| keysym(xkb, sym)));
            let base = levels.next().flatten().unwrap_or_default();
            let shift = levels.next().flatten().unwrap_or_default();
            let altgr = levels.next().flatten().unwrap_or_default();
            let label = |(name, text): &(String, String)| display(name, text);
            let distinct = |level: &(String, String)| {
                let shown = label(level);
                if shown == label(&base) { String::new() } else { shown }
            };
            out.insert(
                code,
                Labels {
                    base: label(&base),
                    shift: distinct(&shift),
                    altgr: distinct(&altgr),
                    name: base.0.clone(),
                },
            );
        }
        (xkb.xkb_keymap_unref)(keymap);
        (xkb.xkb_context_unref)(context);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_LEFTBRACE: u32 = 26;
    const KEY_RIGHTBRACE: u32 = 27;
    const KEY_SEMICOLON: u32 = 39;
    const KEY_APOSTROPHE: u32 = 40;
    const KEY_ENTER: u32 = 28;
    const KEY_A: u32 = 30;
    const KEY_2: u32 = 3;
    const KEY_F8: u32 = 66;

    #[test]
    fn estonian_has_its_letters() {
        let labels = labels(
            "ee",
            "nodeadkeys",
            &[KEY_SEMICOLON, KEY_APOSTROPHE, KEY_LEFTBRACE, KEY_RIGHTBRACE],
        )
        .expect("libxkbcommon loads");
        assert_eq!(labels[&KEY_SEMICOLON].base, "ö");
        assert_eq!(labels[&KEY_APOSTROPHE].base, "ä");
        assert_eq!(labels[&KEY_LEFTBRACE].base, "ü");
        assert_eq!(labels[&KEY_RIGHTBRACE].base, "õ");
        assert_eq!(labels[&KEY_SEMICOLON].shift, "Ö");
    }

    #[test]
    fn us_has_punctuation_and_shift_levels() {
        let labels = labels("us", "", &[KEY_SEMICOLON, KEY_2, KEY_A]).expect("libxkbcommon loads");
        assert_eq!(labels[&KEY_SEMICOLON].base, ";");
        assert_eq!(labels[&KEY_SEMICOLON].shift, ":");
        assert_eq!(labels[&KEY_2].shift, "@");
        assert_eq!(labels[&KEY_A].name, "a");
    }

    #[test]
    fn control_keys_get_names_not_characters() {
        let labels = labels("us", "", &[KEY_ENTER, KEY_F8]).expect("libxkbcommon loads");
        assert_eq!(labels[&KEY_ENTER].base, "Enter");
        assert_eq!(labels[&KEY_F8].base, "F8");
        assert_eq!(labels[&KEY_F8].name, "F8");
    }

    #[test]
    fn an_unknown_layout_gives_nothing() {
        assert!(labels("no-such-layout-xx", "", &[KEY_A]).is_none());
    }

    #[test]
    fn dead_keys_show_their_accent() {
        assert_eq!(display("dead_acute", ""), "´");
        assert_eq!(display("Prior", ""), "PgUp");
        assert_eq!(display("x", "x"), "x");
    }
}
