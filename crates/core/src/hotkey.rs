//! Raccourci global sous forme de texte : « Alt+Space », « Ctrl+Shift+K ».

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Space,
    /// A à Z ou 0 à 9.
    Char(char),
    /// F1 à F24.
    F(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Key,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self {
            ctrl: false,
            alt: true,
            shift: false,
            win: false,
            key: Key::Space,
        }
    }
}

impl Hotkey {
    /// Refuse une touche sans Ctrl, Alt ni Win : elle bloquerait la saisie.
    pub fn parse(s: &str) -> Option<Self> {
        let mut h = Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key: Key::Space,
        };
        let mut key = None;
        for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
            let modifier = match part.as_str() {
                "ctrl" | "control" => &mut h.ctrl,
                "alt" => &mut h.alt,
                "shift" | "maj" => &mut h.shift,
                "win" | "super" => &mut h.win,
                _ => {
                    if key.replace(parse_key(&part)?).is_some() {
                        return None;
                    }
                    continue;
                }
            };
            if std::mem::replace(modifier, true) {
                return None;
            }
        }
        h.key = key?;
        (h.ctrl || h.alt || h.win).then_some(h)
    }
}

fn parse_key(s: &str) -> Option<Key> {
    if s == "space" || s == "espace" {
        return Some(Key::Space);
    }
    let mut chars = s.chars();
    match (chars.next()?, chars.as_str()) {
        (c, "") if c.is_ascii_alphanumeric() => Some(Key::Char(c.to_ascii_uppercase())),
        ('f', n) => n.parse().ok().filter(|n| (1..=24).contains(n)).map(Key::F),
        _ => None,
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.win, "Win"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Space => f.write_str("Space"),
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "F{n}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for s in [
            "Alt+Space",
            "Ctrl+Shift+K",
            "Win+F12",
            "Ctrl+Alt+Shift+Win+0",
        ] {
            assert_eq!(Hotkey::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(Hotkey::parse("alt + espace"), Some(Hotkey::default()));
    }

    #[test]
    fn invalid() {
        for s in [
            "",
            "Alt",
            "K",
            "Shift+K",
            "Alt+Alt+K",
            "Alt+K+J",
            "Alt+F25",
            "Alt+é",
            "Alt+",
        ] {
            assert_eq!(Hotkey::parse(s), None, "{s}");
        }
    }
}
