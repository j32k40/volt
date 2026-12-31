//! Historique du presse-papiers : textes seulement, bornés en nombre, en taille et en âge.

use crate::secret::looks_secret;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const MAX_ENTRIES: usize = 200;
/// Au-delà, un texte n'est pas retenu.
pub const MAX_TEXT: usize = 100_000;
const MAX_TOTAL: usize = 1_000_000;
const MAX_AGE: u64 = 30 * 24 * 3600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub text: String,
    /// Heure de la dernière copie, en secondes depuis 1970.
    pub at: u64,
    /// Texte sans majuscules ni accents, pour chercher sans le recalculer.
    #[serde(skip)]
    folded: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Du plus récent au plus ancien.
    entries: VecDeque<Entry>,
}

impl History {
    /// Retient ce texte en tête, sauf s'il est vide, trop long ou s'il ressemble à un
    /// secret. Renvoie vrai si l'historique a changé.
    pub fn add(&mut self, text: &str, now: u64) -> bool {
        if text.trim().is_empty() || text.len() > MAX_TEXT || looks_secret(text) {
            return false;
        }
        self.entries.retain(|e| e.text != text);
        self.entries.push_front(Entry {
            text: text.to_owned(),
            at: now,
            folded: crate::text::fold(text),
        });
        self.trim(now);
        true
    }

    /// Oublie ce qui est trop ancien ou dépasse les limites. Vrai si quelque chose l'était.
    pub fn trim(&mut self, now: u64) -> bool {
        let before = self.entries.len();
        let mut total = 0;
        self.entries.retain(|e| {
            total += e.text.len();
            now.saturating_sub(e.at) <= MAX_AGE && total <= MAX_TOTAL
        });
        self.entries.truncate(MAX_ENTRIES);
        self.entries.len() < before
    }

    pub fn forget(&mut self, text: &str) {
        self.entries.retain(|e| e.text != text);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Textes qui contiennent tous les mots de `query`, du plus récent au plus ancien.
    pub fn search<'a>(&'a self, query: &str) -> impl Iterator<Item = &'a Entry> {
        let query = crate::text::fold(query);
        self.entries.iter().filter(move |e| {
            let mut words = query.split_whitespace();
            words.all(|w| e.folded.contains(w))
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, toml::ser::Error> {
        toml::to_string(self).map(String::into_bytes)
    }

    /// `None` si le fichier a été abîmé.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut history: Self = toml::from_str(std::str::from_utf8(bytes).ok()?).ok()?;
        for entry in &mut history.entries {
            entry.folded = crate::text::fold(&entry.text);
        }
        Some(history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(h: &History, query: &str) -> Vec<String> {
        h.search(query).map(|e| e.text.clone()).collect()
    }

    #[test]
    fn newest_first_without_duplicates() {
        let mut h = History::default();
        for (n, text) in ["Un café", "deux", "Un café", "   ", "Soleil2024"]
            .iter()
            .enumerate()
        {
            h.add(text, n as u64);
        }
        assert_eq!(texts(&h, ""), ["Un café", "deux"]);
        assert_eq!(texts(&h, "cafe UN"), ["Un café"]);
        h.forget("Un café");
        assert_eq!(texts(&h, ""), ["deux"]);
    }

    #[test]
    fn size_number_and_age_are_bounded() {
        let mut h = History::default();
        assert!(!h.add(&"a ".repeat(MAX_TEXT), 0));
        for n in 0..300 {
            h.add(&format!("texte {n}"), 0);
        }
        assert_eq!(h.entries.len(), MAX_ENTRIES);
        for n in 0..20 {
            h.add(&format!("{n} {}", "mot ".repeat(20_000)), 10);
        }
        assert!(h.entries.iter().map(|e| e.text.len()).sum::<usize>() <= MAX_TOTAL);
        assert!(!h.trim(MAX_AGE));
        assert!(h.trim(MAX_AGE + 11));
        assert!(h.is_empty());
    }

    #[test]
    fn saved_and_read_back() {
        let mut h = History::default();
        for text in ["a\r\nb\tc", "'''\"\"\"\\", "日本 \u{1F600}", "fin\u{0}"] {
            assert!(h.add(text, 7), "{text}");
        }
        let bytes = h.to_bytes().unwrap();
        assert_eq!(History::from_bytes(&bytes), Some(h));
        assert_eq!(History::from_bytes(b"entries = 3"), None);
        assert_eq!(History::from_bytes(b"\xFF"), None);
    }
}
