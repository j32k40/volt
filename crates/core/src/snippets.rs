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

    /// Une ligne des réglages : « mot-clé, texte », où `\n` est un saut de ligne.
    pub fn from_line(line: &str) -> Option<Self> {
        let (keyword, text) = line.split_once(',')?;
        let mut out = String::new();
        let mut chars = text.trim().chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    // Un chemin de Windows écrit tel quel reste lisible.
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
        let text = self.text.replace('\\', "\\\\");
        let text = text.replace('\n', "\\n").replace('\t', "\\t");
        format!("{}, {text}", self.keyword)
    }
}

/// Une touche pressée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Char(char),
    Backspace,
    /// Tout ce qui déplace le curseur ou change de fenêtre : un nouveau mot commence.
    Elsewhere,
    /// Une lettre que Volt ne sait pas lire, comme un accent composé en deux touches : le
    /// mot en cours ne peut plus être une abréviation.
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
}

impl Expander {
    pub fn new(shortcuts: Vec<TextShortcut>) -> Self {
        Self {
            shortcuts,
            word: String::new(),
            whole: true,
        }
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
                    .find(|s| self.whole && s.keyword == self.word);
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
        for bad in ["", "abc", "a, x", "deux mots, x", "vide,  "] {
            assert_eq!(TextShortcut::from_line(bad), None, "{bad}");
        }
    }
}
