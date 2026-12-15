//! The keymaps the text is typed with. A virtual keyboard brings its own keymap, so each character gets a key of
//! its own and the layout of the real keyboard does not matter.

/// The key codes the characters are put on: those of the digit and letter block of a real keyboard (1 to -, Q to ],
/// A to ', Z to /). The compositor matches key binds by key code too, and codes beyond these are the function,
/// media, brightness and power keys, which are bound without a modifier; these are not.
const SAFE_KEYS: [std::ops::RangeInclusive<u32>; 4] = [2..=13, 16..=27, 30..=40, 44..=53];

/// Keys in one keymap: how many SAFE_KEYS holds.
pub const MAX_KEYS: usize = 45;

/// The key code of the `index`th key of a keymap.
fn key_code(index: usize) -> u32 {
    SAFE_KEYS
        .iter()
        .flat_map(|range| range.clone())
        .nth(index)
        .expect("a keymap holds at most MAX_KEYS keys")
}

/// xkb key codes are the kernel's (which the key request takes) plus 8.
const XKB_OFFSET: u32 = 8;

/// A stretch of the text that fits one keymap.
#[derive(Debug, PartialEq)]
pub struct Segment {
    /// The xkb keymap, one key per distinct character.
    pub keymap: String,
    /// The key codes to press, in order, as the key request takes them.
    pub keys: Vec<u32>,
}

/// The xkb name of the key symbol that types `c`; None for what cannot be typed (control characters).
fn keysym(c: char) -> Option<String> {
    match c {
        '\n' => Some("Return".to_string()),
        '\t' => Some("Tab".to_string()),
        c if c.is_control() => None,
        c => Some(format!("U{:04X}", c as u32)),
    }
}

fn keymap(keysyms: &[String]) -> String {
    let mut codes = String::new();
    let mut symbols = String::new();
    for (i, keysym) in keysyms.iter().enumerate() {
        let key = key_code(i);
        codes.push_str(&format!("<K{key}> = {};\n", key + XKB_OFFSET));
        symbols.push_str(&format!("key <K{key}> {{[{keysym}]}};\n"));
    }
    format!(
        "xkb_keymap {{\n\
         xkb_keycodes \"dots-type\" {{\nminimum = {XKB_OFFSET};\nmaximum = {};\n{codes}}};\n\
         xkb_types \"dots-type\" {{ include \"complete\" }};\n\
         xkb_compatibility \"dots-type\" {{ include \"complete\" }};\n\
         xkb_symbols \"dots-type\" {{\n{symbols}}};\n\
         }};\n",
        SAFE_KEYS[SAFE_KEYS.len() - 1].end() + XKB_OFFSET
    )
}

/// The text as segments, a new one whenever a keymap is full.
pub fn plan(text: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut keysyms: Vec<String> = Vec::new();
    let mut keys = Vec::new();
    for keysym in text.chars().filter_map(keysym) {
        let known = keysyms.iter().position(|k| *k == keysym);
        if known.is_none() && keysyms.len() == MAX_KEYS {
            segments.push(Segment {
                keymap: keymap(&keysyms),
                keys: std::mem::take(&mut keys),
            });
            keysyms.clear();
        }
        let index = keysyms.iter().position(|k| *k == keysym).unwrap_or_else(|| {
            keysyms.push(keysym);
            keysyms.len() - 1
        });
        keys.push(key_code(index));
    }
    if !keys.is_empty() {
        segments.push(Segment {
            keymap: keymap(&keysyms),
            keys,
        });
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_each_distinct_character_one_key() {
        let segments = plan("allõ");
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].keys, [2, 3, 3, 4]);
        let keymap = &segments[0].keymap;
        assert!(keymap.contains("<K2> = 10;\n<K3> = 11;\n<K4> = 12;\n"));
        assert!(keymap.contains("key <K2> {[U0061]};\nkey <K3> {[U006C]};\nkey <K4> {[U00F5]};\n"));
        assert!(keymap.contains("minimum = 8;\nmaximum = 61;\n"));
    }

    #[test]
    fn should_type_newline_and_tab_as_their_keys_and_drop_other_control_characters() {
        let segments = plan("a\r\n\tb\u{1b}\u{7f}");
        assert_eq!(segments[0].keys, [2, 3, 4, 5]);
        assert!(segments[0].keymap.contains("key <K3> {[Return]};\nkey <K4> {[Tab]};\n"));
    }

    #[test]
    fn should_name_characters_beyond_the_basic_plane() {
        assert!(plan("€😀")[0].keymap.contains("{[U20AC]};\nkey <K3> {[U1F600]};"));
    }

    #[test]
    fn should_start_a_new_keymap_when_one_is_full() {
        let distinct: String = (0..MAX_KEYS as u32 + 2)
            .filter_map(|i| char::from_u32(0x4E00 + i))
            .collect();
        let text = format!("{distinct}{}", '\u{4E00}');
        let segments = plan(&text);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].keys.len(), MAX_KEYS);
        assert_eq!(segments[1].keys, [2, 3, 4]);
        assert!(segments[1].keymap.contains("key <K4> {[U4E00]};"));
    }

    #[test]
    fn should_only_press_keys_of_the_digit_and_letter_block() {
        assert_eq!(
            SAFE_KEYS.iter().map(|range| range.clone().count()).sum::<usize>(),
            MAX_KEYS
        );
        let text: String = (0..500).filter_map(|i| char::from_u32(0x4E00 + i)).collect();
        let segments = plan(&text);
        assert_eq!(segments.len(), 500_usize.div_ceil(MAX_KEYS));
        let is_safe = |key: &u32| SAFE_KEYS.iter().any(|range| range.contains(key));
        assert!(segments.iter().all(|segment| segment.keys.iter().all(is_safe)));
    }

    #[test]
    fn should_plan_nothing_for_nothing_typable() {
        assert!(plan("").is_empty());
        assert!(plan("\r\u{0}").is_empty());
    }
}
