//! Raccourcis de texte : une abréviation, tapée dans n'importe quelle appli, est remplacée
//! par le texte associé.

use serde::{Deserialize, Serialize};

const MAX_KEYWORD: usize = 32;
const MAX_TEXT: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextShortcut {
    pub keyword: String,
    pub text: String,
}

impl TextShortcut {
    pub fn is_valid(&self) -> bool {
        let len = self.keyword.chars().count();
        // Une seule lettre remplacerait sans cesse « a » ou « y ».
        (2..=MAX_KEYWORD).contains(&len)
            && !self
                .keyword
                .contains(|c: char| c.is_whitespace() || c.is_control())
            && !self.text.is_empty()
            && self.text.len() <= MAX_TEXT
            && !self
                .text
                .contains(|c: char| c.is_control() && !matches!(c, '\n' | '\t'))
    }

    /// Une ligne des réglages : « mot-clé, texte ». `\n` est un saut de ligne et `\\` une
    /// barre, sauf dans un chemin de Windows, pris tel quel.
    pub fn from_line(line: &str) -> Option<Self> {
        let (keyword, text) = line.split_once(',')?;
        let text = text.trim();
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if !is_plain_path(text) => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('\\') => out.push('\\'),
                    Some(other) => out.extend(['\\', other]),
                    None => out.push('\\'),
                },
                _ => out.push(c),
            }
        }
        let shortcut = Self {
            keyword: keyword.trim().to_owned(),
            text: out,
        };
        shortcut.is_valid().then_some(shortcut)
    }

    pub fn to_line(&self) -> String {
        if is_plain_path(&self.text) && !self.text.contains('\n') {
            return format!("{}, {}", self.keyword, self.text);
        }
        let text = self.text.replace('\\', "\\\\").replace('\n', "\\n");
        format!("{}, {text}", self.keyword)
    }
}

/// « C:\temp » ou « \\serveur\notes », avec des barres simples.
fn is_plain_path(text: &str) -> bool {
    let rest = match text.as_bytes() {
        [drive, b':', b'\\'] => return drive.is_ascii_alphabetic(),
        [drive, b':', rest @ ..] if drive.is_ascii_alphabetic() => rest,
        [b'\\', rest @ ..] => rest,
        _ => return false,
    };
    matches!(rest, [b'\\', next, ..] if *next != b'\\')
}

/// Lettre obtenue par un accent tapé en deux touches, comme « ^ » puis « e ». `None` si
/// les deux restent séparés.
pub fn accented(mark: char, letter: char) -> Option<char> {
    let mark = match mark {
        '^' => '\u{302}',
        '¨' => '\u{308}',
        '`' => '\u{300}',
        '´' => '\u{301}',
        '~' => '\u{303}',
        _ => return None,
    };
    unicode_normalization::char::compose(letter, mark)
}

/// Une touche pressée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Char(char),
    Backspace,
    /// Tout ce qui déplace le curseur ou change de fenêtre : un nouveau mot commence.
    Elsewhere,
    /// Une frappe que Volt ne sait pas lire : le mot en cours ne peut plus être une
    /// abréviation.
    Unknown,
}

/// Remplacement à faire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// Caractères à effacer avant le curseur, dont celui qui vient de finir le mot.
    pub erase: usize,
    pub text: String,
}

/// Suit le mot en cours de frappe, et lui seul. Rien n'est enregistré.
pub struct Expander {
    shortcuts: Vec<TextShortcut>,
    word: String,
    /// Faux si le mot a commencé avant que Volt ne le suive, ou s'il est trop long.
    whole: bool,
    /// Remplacement pas encore fait, avec ce qui a été tapé depuis.
    waiting: Option<Replacement>,
}

impl Expander {
    pub fn new(shortcuts: Vec<TextShortcut>) -> Self {
        Self {
            shortcuts,
            word: String::new(),
            whole: true,
            waiting: None,
        }
    }

    /// Suit une touche. Le remplacement est à demander à `take`, quand rien n'empêche plus
    /// de le faire : ce qui est tapé entre-temps est effacé puis écrit de nouveau.
    pub fn press(&mut self, key: Typed) {
        match (key, &mut self.waiting) {
            (Typed::Char(c), Some(waiting)) => {
                waiting.erase += 1;
                waiting.text.push(c);
            }
            // Le curseur a bougé, ou l'utilisateur corrige : l'abréviation reste.
            _ => self.waiting = None,
        }
        let Some(found) = self.typed(key) else {
            return;
        };
        match &mut self.waiting {
            Some(waiting) => {
                for _ in 0..found.erase {
                    waiting.text.pop();
                }
                waiting.text.push_str(&found.text);
            }
            None => self.waiting = Some(found),
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn take(&mut self) -> Option<Replacement> {
        self.waiting.take()
    }

    /// Une abréviation est remplacée quand une espace ou un signe la termine : jamais au
    /// milieu d'un mot.
    pub fn typed(&mut self, key: Typed) -> Option<Replacement> {
        match key {
            Typed::Elsewhere => self.forget(),
            Typed::Unknown => self.whole = false,
            Typed::Backspace => {
                // Effacer au-delà du mot suivi : ce qui précède est inconnu.
                if self.word.pop().is_none() {
                    self.whole = false;
                }
            }
            Typed::Char(c) if c.is_alphanumeric() => self.push(c),
            Typed::Char(c) => {
                let found = self
                    .shortcuts
                    .iter()
                    .find(|s| self.whole && s.keyword == self.word)
                    .filter(|_| !self.continues(c));
                if let Some(found) = found {
                    let done = Replacement {
                        erase: self.word.chars().count() + 1,
                        text: format!("{}{c}", found.text),
                    };
                    self.forget();
                    return Some(done);
                }
                if c.is_whitespace() || c.is_control() {
                    self.forget();
                } else {
                    self.push(c);
                }
            }
        }
        None
    }

    /// Vrai si une autre abréviation, comme « c++ » après « c+ », est encore possible.
    fn continues(&self, c: char) -> bool {
        let mut others = self.shortcuts.iter();
        others.any(|s| {
            s.keyword
                .strip_prefix(&self.word)
                .is_some_and(|r| r.starts_with(c))
        })
    }

    fn push(&mut self, c: char) {
        if self.word.chars().count() < MAX_KEYWORD {
            self.word.push(c);
        } else {
            self.word.clear();
            self.whole = false;
        }
    }

    fn forget(&mut self) {
        self.word.clear();
        self.whole = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(keyword: &str, text: &str) -> TextShortcut {
        TextShortcut {
            keyword: keyword.into(),
            text: text.into(),
        }
    }

    /// Ce que contient le champ après cette frappe. `<` efface, `|` clique ailleurs, `ê` se
    /// compose en deux touches.
    fn field(typed: &str) -> String {
        let list = vec![
            shortcut("cdt", "Cordialement,\nZoé"),
            shortcut(";adr", "1 rue de l'Été"),
            shortcut("c++", "C plus plus"),
        ];
        let mut expander = Expander::new(list);
        let mut out = String::new();
        for c in typed.chars() {
            let key = match c {
                '<' => Typed::Backspace,
                '|' => Typed::Elsewhere,
                'ê' => Typed::Unknown,
                c => Typed::Char(c),
            };
            match key {
                Typed::Char(c) => out.push(c),
                Typed::Backspace => drop(out.pop()),
                Typed::Unknown => out.push(c),
                Typed::Elsewhere => {}
            }
            if let Some(r) = expander.typed(key) {
                for _ in 0..r.erase {
                    out.pop();
                }
                out.push_str(&r.text);
            }
        }
        out
    }

    #[test]
    fn whole_words_are_replaced() {
        assert_eq!(field("ok cdt "), "ok Cordialement,\nZoé ");
        assert_eq!(field("cdt."), "Cordialement,\nZoé.");
        assert_eq!(field(";adr, puis"), "1 rue de l'Été, puis");
        assert_eq!(field("c++ "), "C plus plus ");
        assert_eq!(field("cdr<t "), "Cordialement,\nZoé ");
    }

    #[test]
    fn an_abbreviation_can_begin_another() {
        let list = vec![shortcut("c+", "un"), shortcut("c++", "deux")];
        for (typed, erase, text) in [("c+ ", 3, "un "), ("c++ ", 4, "deux ")] {
            let mut expander = Expander::new(list.clone());
            let found = typed.chars().filter_map(|c| expander.typed(Typed::Char(c)));
            let expected = Replacement {
                erase,
                text: text.into(),
            };
            assert_eq!(found.collect::<Vec<_>>(), [expected]);
        }
    }

    #[test]
    fn what_is_typed_before_the_replacement_is_kept() {
        let list = vec![shortcut("cdt", "Cordialement"), shortcut("bjr", "Bonjour")];
        let after = |typed: &str| {
            let mut expander = Expander::new(list.clone());
            for c in typed.chars() {
                expander.press(match c {
                    '<' => Typed::Backspace,
                    '|' => Typed::Elsewhere,
                    c => Typed::Char(c),
                });
            }
            expander.take().map(|r| (r.erase, r.text))
        };
        assert_eq!(after("cdt x"), Some((5, "Cordialement x".into())));
        assert_eq!(
            after("cdt bjr, a"),
            Some((10, "Cordialement Bonjour, a".into()))
        );
        assert_eq!(after("cdt |"), None);
        assert_eq!(after("cdt <"), None);
        assert_eq!(after("cdt"), None);
    }

    #[test]
    fn accents_typed_with_two_keys() {
        assert_eq!(accented('^', 'e'), Some('ê'));
        assert_eq!(accented('¨', 'I'), Some('Ï'));
        assert_eq!(accented('^', 't'), None);
        assert_eq!(accented('x', 'e'), None);
    }

    #[test]
    fn nothing_else_is_touched() {
        for typed in [
            "cdts ", "xcdt ", "CDT ", "cdt", "a-cdt ", "l'cdt ", "c+ ", "êcdt ",
        ] {
            assert_eq!(field(typed), typed);
        }
        // Mot commencé avant une correction dont le début est inconnu.
        assert_eq!(field("x|<cdt "), "cdt ");
        assert_eq!(
            field(&format!("{}cdt ", "a".repeat(33))),
            format!("{}cdt ", "a".repeat(33))
        );
        // Un clic commence un nouveau mot.
        assert_eq!(field("x|cdt "), "xCordialement,\nZoé ");
    }

    #[test]
    fn settings_lines_round_trip() {
        for s in [
            shortcut("cdt", "Cordialement,\nZoé"),
            shortcut(";x", r"C:\new\table, a"),
            shortcut("tab", "a\tb\\"),
        ] {
            assert_eq!(TextShortcut::from_line(&s.to_line()), Some(s));
        }
        let typed = TextShortcut::from_line(r"doc, C:\Users\Zoé").unwrap();
        assert_eq!(typed.text, r"C:\Users\Zoé");
        for path in [r"C:\temp\notes", r"\\serveur\nas", r"C:\"] {
            let typed = TextShortcut::from_line(&format!("doc, {path}")).unwrap();
            assert_eq!(typed.text, path);
            assert_eq!(TextShortcut::from_line(&typed.to_line()), Some(typed));
        }
        for text in ["C:\\new\nligne", "\\\\nas\n\\", "\\", "\\\\"] {
            let s = shortcut("abc", text);
            assert_eq!(TextShortcut::from_line(&s.to_line()), Some(s));
        }
        for bad in ["", "abc", "a, x", "deux mots, x", "vide,  "] {
            assert_eq!(TextShortcut::from_line(bad), None, "{bad}");
        }
    }
}
