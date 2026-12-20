//! Keysym mapping for X11 keyboard input.
//!
//! X11 addresses keys by keysym, a 32-bit symbol, and the server's keyboard
//! mapping translates keycodes to keysyms. This module holds the bounded
//! symbol table and the mapping-row lookup; [`super::input`] fetches the live
//! keyboard mapping and injects the events.
//!
//! # Bounds
//!
//! - Text input covers Latin-1: printable ASCII, `U+00A0..=U+00FF`, newline and
//!   tab. Characters outside that range have no keysym a stock layout is
//!   guaranteed to produce, so they are refused with a typed error instead of
//!   being silently dropped.
//! - Only the first two levels of a keycode (base and shift) are used.
//!   `AltGr`-only symbols are refused rather than guessed.

/// No symbol is mapped to this keycode level.
const NO_SYMBOL: u32 = 0;

/// The base for Unicode keysyms above Latin-1 (`0x01000000 | codepoint`).
const UNICODE_KEYSYM_BASE: u32 = 0x0100_0000;

/// `XK_BackSpace`.
const BACKSPACE: u32 = 0xff08;
/// `XK_Tab`.
const TAB: u32 = 0xff09;
/// `XK_Return`.
const RETURN: u32 = 0xff0d;
/// `XK_Escape`.
const ESCAPE: u32 = 0xff1b;
/// `XK_Shift_L`.
const SHIFT_LEFT: u32 = 0xffe1;
/// `XK_Shift_R`.
const SHIFT_RIGHT: u32 = 0xffe2;
/// `XK_Control_L`.
const CONTROL_LEFT: u32 = 0xffe3;
/// `XK_Alt_L`.
const ALT_LEFT: u32 = 0xffe9;
/// `XK_Super_L`.
const SUPER_LEFT: u32 = 0xffeb;

/// The key symbol for a contract key name.
///
/// Names are case-insensitive and mirror the Windows backend: modifiers
/// (`ctrl`, `shift`, `alt`, `meta` and their aliases), editing keys (`enter`,
/// `tab`, `escape`, `space`, `backspace`, `delete`), navigation keys (`up`,
/// `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`, `insert`),
/// `f1` through `f24` and any single character.
#[must_use]
pub(crate) fn key_symbol(name: &str) -> Option<u32> {
    let normalized = name.trim().to_ascii_lowercase();
    let symbol = match normalized.as_str() {
        "ctrl" | "control" => CONTROL_LEFT,
        "shift" => SHIFT_LEFT,
        "alt" | "option" => ALT_LEFT,
        "meta" | "win" | "super" | "cmd" | "command" => SUPER_LEFT,
        "enter" | "return" => RETURN,
        "tab" => TAB,
        "escape" | "esc" => ESCAPE,
        "space" => 0x20,
        "backspace" => BACKSPACE,
        "delete" | "del" => 0xffff,
        "up" => 0xff52,
        "down" => 0xff54,
        "left" => 0xff51,
        "right" => 0xff53,
        "home" => 0xff50,
        "end" => 0xff57,
        "pageup" | "page_up" => 0xff55,
        "pagedown" | "page_down" => 0xff56,
        "insert" | "ins" => 0xff63,
        _ => function_symbol(&normalized).or_else(|| single_character(&normalized))?,
    };
    Some(symbol)
}

/// `XK_F1` through `XK_F24` for names like `f1`.
fn function_symbol(normalized: &str) -> Option<u32> {
    let number = normalized.strip_prefix('f')?;
    let number: u32 = number.parse().ok()?;
    if (1..=24).contains(&number) {
        // XK_F1 is 0xffbe and the function keys are consecutive.
        Some(0xffbe_u32.checked_add(number - 1)?)
    } else {
        None
    }
}

/// The symbol for a one-character name, if the name is exactly one character.
fn single_character(normalized: &str) -> Option<u32> {
    let mut characters = normalized.chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) => Some(character_symbol(character)),
        _ => None,
    }
}

/// The symbol for a character typed as text, if the bounded table supports it.
///
/// Latin-1 characters map to their own code point, newline and carriage
/// return map to Return and tab maps to Tab. Everything else is refused.
#[must_use]
pub(crate) fn text_symbol(character: char) -> Option<u32> {
    match character {
        '\n' | '\r' => Some(RETURN),
        '\t' => Some(TAB),
        ' '..='~' | '\u{a0}'..='\u{ff}' => Some(u32::from(character)),
        _ => None,
    }
}

/// The symbol for a character used as a key name.
///
/// Latin-1 characters use their own code point; other characters use the
/// Unicode keysym encoding, which a remapped layout may provide.
fn character_symbol(character: char) -> u32 {
    match character {
        '\r' | '\n' => RETURN,
        '\t' => TAB,
        '\u{8}' => BACKSPACE,
        ' '..='~' | '\u{a0}'..='\u{ff}' => u32::from(character),
        _ => UNICODE_KEYSYM_BASE | u32::from(character),
    }
}

/// One keycode row of the server's keyboard mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRow {
    /// The X11 keycode.
    pub(crate) keycode: u8,
    /// The keysyms produced at each level, base level first.
    pub(crate) symbols: Vec<u32>,
}

/// The server's keyboard mapping, one row per keycode.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KeyMap {
    /// Rows ordered by keycode.
    pub(crate) rows: Vec<KeyRow>,
}

impl KeyMap {
    /// Build the rows from the flat `GetKeyboardMapping` reply.
    ///
    /// `first_keycode` is the code of the first row and `keysyms_per_keycode`
    /// the row width. A zero width describes no rows.
    #[must_use]
    pub(crate) fn new(first_keycode: u8, keysyms_per_keycode: u8, keysyms: &[u32]) -> Self {
        let width = usize::from(keysyms_per_keycode);
        if width == 0 {
            return Self::default();
        }
        let rows = keysyms
            .chunks_exact(width)
            .enumerate()
            .filter_map(|(index, symbols)| {
                // A valid X11 mapping has at most 256 rows starting at a
                // keycode, so both conversions are bounds rather than errors
                // that could describe a real mapping.
                let offset = u8::try_from(index).ok()?;
                let keycode = first_keycode.checked_add(offset)?;
                Some(KeyRow {
                    keycode,
                    symbols: symbols.to_vec(),
                })
            })
            .collect();
        Self { rows }
    }

    /// Find the keycode and shift level that produce `symbol`.
    ///
    /// The returned flag is true when the symbol is on the shift level. Only
    /// the base and shift levels are searched; a symbol found at a higher
    /// level is treated as absent.
    #[must_use]
    pub(crate) fn lookup(&self, symbol: u32) -> Option<(u8, bool)> {
        if symbol == NO_SYMBOL {
            return None;
        }
        for row in &self.rows {
            match row
                .symbols
                .iter()
                .position(|candidate| *candidate == symbol)
            {
                Some(0) => return Some((row.keycode, false)),
                Some(1) => return Some((row.keycode, true)),
                Some(_) | None => {}
            }
        }
        None
    }

    /// The keycode of a Shift key, if the layout has one.
    #[must_use]
    pub(crate) fn shift_keycode(&self) -> Option<u8> {
        self.lookup(SHIFT_LEFT)
            .or_else(|| self.lookup(SHIFT_RIGHT))
            .map(|(keycode, _shift)| keycode)
    }
}

#[cfg(test)]
mod tests {
    use super::{text_symbol, KeyMap, NO_SYMBOL, RETURN, TAB};

    #[test]
    fn named_keys_are_case_insensitive() {
        assert_eq!(super::key_symbol("CTRL"), Some(0xffe3));
        assert_eq!(super::key_symbol("Enter"), Some(0xff0d));
        assert_eq!(super::key_symbol("escape"), Some(0xff1b));
        assert_eq!(super::key_symbol("shift"), Some(0xffe1));
    }

    #[test]
    fn function_keys_are_bounded_to_f24() {
        assert_eq!(super::key_symbol("f1"), Some(0xffbe));
        assert_eq!(super::key_symbol("f12"), Some(0xffc9));
        assert_eq!(super::key_symbol("f24"), Some(0xffd5));
        assert_eq!(super::key_symbol("f25"), None);
        assert_eq!(super::key_symbol("f0"), None);
    }

    #[test]
    fn unknown_names_are_refused() {
        assert_eq!(super::key_symbol("not-a-key"), None);
        assert_eq!(super::key_symbol(""), None);
        assert_eq!(super::key_symbol("   "), None);
    }

    #[test]
    fn single_character_names_use_their_keysym() {
        assert_eq!(super::key_symbol("a"), Some(0x61));
        assert_eq!(super::key_symbol("é"), Some(0xe9));
        assert_eq!(super::key_symbol("界"), Some(0x0100_754c));
    }

    #[test]
    fn text_is_bounded_to_latin1_and_whitespace() {
        assert_eq!(text_symbol('a'), Some(0x61));
        assert_eq!(text_symbol('é'), Some(0xe9));
        assert_eq!(text_symbol('\n'), Some(RETURN));
        assert_eq!(text_symbol('\t'), Some(TAB));
        assert_eq!(text_symbol('界'), None);
        assert_eq!(text_symbol('🚀'), None);
    }

    #[test]
    fn a_zero_width_mapping_has_no_rows() {
        let map = KeyMap::new(8, 0, &[0x61]);
        assert!(matches!(map.rows.as_slice(), []));
        assert_eq!(map.lookup(0x61), None);
        assert_eq!(map.shift_keycode(), None);
    }

    #[test]
    fn rows_map_keycodes_to_base_and_shift_levels() {
        let map = KeyMap::new(8, 2, &[0x61, 0x41, 0x62, 0x42]);
        assert_eq!(map.lookup(0x61), Some((8, false)));
        assert_eq!(map.lookup(0x41), Some((8, true)));
        assert_eq!(map.lookup(0x62), Some((9, false)));
        assert_eq!(map.lookup(0x42), Some((9, true)));
        assert_eq!(map.lookup(0x63), None);
    }

    #[test]
    fn symbols_beyond_the_shift_level_are_not_used() {
        let map = KeyMap::new(8, 3, &[0x61, 0x41, 0xe9]);
        assert_eq!(map.lookup(0xe9), None);
    }

    #[test]
    fn the_shift_keycode_is_found_when_mapped() {
        let map = KeyMap::new(50, 2, &[0xffe1, 0, 0xffe2, 0]);
        assert_eq!(map.shift_keycode(), Some(50));
        assert_eq!(KeyMap::new(8, 1, &[0x61]).shift_keycode(), None);
    }

    #[test]
    fn the_no_symbol_entry_is_never_matched() {
        let map = KeyMap::new(8, 2, &[0, 0]);
        assert_eq!(map.lookup(NO_SYMBOL), None);
    }
}
