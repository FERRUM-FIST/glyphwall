//! Keyboard shortcuts as text (`ctrl+alt+shift+p`) and as the numbers Windows wants.

use std::fmt;

/// Modifier bits with the values of the Win32 `MOD_*` constants.
pub const ALT: u8 = 1;
pub const CTRL: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;

const MODIFIERS: [(u8, &str); 4] = [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift"), (WIN, "Win")];

/// Named keys with their Win32 virtual-key codes. Letters, digits and F1-F24 are computed.
const KEYS: [(u8, &str); 13] = [
    (0x13, "Pause"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2d, "Insert"),
    (0x2e, "Delete"),
    (0x91, "ScrollLock"),
];
const F1: u8 = 0x70;
const F13: u8 = 0x7c;
const F24: u8 = 0x87;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u8,
    /// Win32 virtual-key code.
    pub key: u8,
}

impl Hotkey {
    pub const fn new(modifiers: u8, key: u8) -> Self {
        Self { modifiers, key }
    }

    /// Parses `ctrl+alt+p` in any order of modifiers and any case. A shortcut is taken away from every
    /// other program, so keys that are needed for typing must come with Ctrl, Alt or Win.
    pub fn parse(s: &str) -> Option<Self> {
        let (mut modifiers, mut key) = (0, None);
        for part in s.split('+').map(str::trim) {
            let part = if part.eq_ignore_ascii_case("control") { "Ctrl" } else { part };
            match MODIFIERS.iter().find(|(_, name)| name.eq_ignore_ascii_case(part)) {
                Some((bit, _)) => modifiers |= bit,
                None if key.is_none() => key = Some(parse_key(part)?),
                None => return None,
            }
        }
        let key = key?;
        let harmless_alone = matches!(key, 0x13 | 0x91 | F13..=F24);
        (harmless_alone || modifiers & (CTRL | ALT | WIN) != 0).then_some(Self { modifiers, key })
    }
}

fn parse_key(s: &str) -> Option<u8> {
    if let [c] = s.as_bytes() {
        return c.is_ascii_alphanumeric().then(|| c.to_ascii_uppercase());
    }
    if let Some((code, _)) = KEYS.iter().find(|(_, name)| name.eq_ignore_ascii_case(s)) {
        return Some(*code);
    }
    let n: u8 = s.strip_prefix(['f', 'F'])?.parse().ok()?;
    (1..=24).contains(&n).then(|| F1 + n - 1)
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (_, name) in MODIFIERS.iter().filter(|(bit, _)| self.modifiers & bit != 0) {
            write!(f, "{name}+")?;
        }
        match self.key {
            F1..=F24 => write!(f, "F{}", self.key - F1 + 1),
            key => match KEYS.iter().find(|(code, _)| *code == key) {
                Some((_, name)) => f.write_str(name),
                None => write!(f, "{}", key as char),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_in_any_order_and_prints_one_way() {
        let p = Hotkey::new(CTRL | ALT | SHIFT, b'P');
        for text in ["ctrl+alt+shift+p", "Shift + Control + ALT + P", "P+shift+alt+ctrl"] {
            assert_eq!(Hotkey::parse(text), Some(p), "{text}");
        }
        assert_eq!(p.to_string(), "Ctrl+Alt+Shift+P");
    }

    #[test]
    fn every_key_round_trips() {
        let keys = (b'A'..=b'Z').chain(b'0'..=b'9').chain(F1..=F24).chain(KEYS.map(|k| k.0));
        for key in keys {
            let h = Hotkey::new(CTRL | WIN, key);
            assert_eq!(Hotkey::parse(&h.to_string()), Some(h));
        }
    }

    #[test]
    fn refuses_what_would_break_typing_or_makes_no_sense() {
        for bad in ["", "p", "shift+p", "f5", "ctrl", "ctrl+", "ctrl+p+n", "ctrl+f25", "ctrl+f0", "ctrl+ü", "none"] {
            assert_eq!(Hotkey::parse(bad), None, "{bad:?}");
        }
        assert!(Hotkey::parse("pause").is_some() && Hotkey::parse("F13").is_some());
    }
}
