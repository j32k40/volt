//! Correspondance approchée pour les applis et les commandes.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Requête préparée une fois, puis comparée à de nombreux noms.
pub struct Fuzzy {
    pattern: Pattern,
    matcher: Matcher,
    buf: Vec<char>,
    folded: String,
}

impl Fuzzy {
    pub fn new(query: &str) -> Self {
        let folded = crate::text::fold(query.trim());
        Self {
            pattern: Pattern::new(
                &folded,
                CaseMatching::Ignore,
                Normalization::Smart,
                nucleo_matcher::pattern::AtomKind::Fuzzy,
            ),
            matcher: Matcher::new(Config::DEFAULT),
            buf: Vec::new(),
            folded,
        }
    }

    /// Score de `candidate`, ou `None` s'il ne correspond pas. Un nom exact ou
    /// un début de nom passe devant une correspondance éparse.
    pub fn score(&mut self, candidate: &str) -> Option<u32> {
        if self.folded.is_empty() {
            return None;
        }
        let name = crate::text::fold(candidate);
        let base = self
            .pattern
            .score(Utf32Str::new(&name, &mut self.buf), &mut self.matcher)?;
        let bonus = if name == self.folded {
            200
        } else if name.starts_with(&self.folded) {
            80
        } else {
            0
        };
        Some(base + bonus)
    }

    /// Vrai si la requête, d'au moins trois lettres, est le début de `candidate`.
    pub fn begins(&self, candidate: &str) -> bool {
        self.folded.len() >= 3 && crate::text::fold(candidate).starts_with(&self.folded)
    }

    /// Vrai si une seule faute (lettre en trop, manquante, remplacée ou inversée avec sa
    /// voisine) sépare la requête du début d'un mot de `candidate`.
    pub fn is_typo_of(&self, candidate: &str) -> bool {
        let query: Vec<char> = self.folded.chars().collect();
        if query.len() < MIN_TYPO {
            return false;
        }
        let name: Vec<char> = crate::text::fold(candidate).chars().collect();
        (0..name.len())
            .filter(|&at| at == 0 || !name[at - 1].is_alphanumeric())
            .any(|at| one_mistake(&query, &name[at..]))
    }
}

/// En dessous, une lettre de différence rapproche des mots sans rapport.
const MIN_TYPO: usize = 4;

fn one_mistake(query: &[char], name: &[char]) -> bool {
    let same = query.iter().zip(name).take_while(|(a, b)| a == b).count();
    let (q, n) = (&query[same..], &name[same..]);
    if q.is_empty() {
        return true;
    }
    n.starts_with(&q[1..])
        || !n.is_empty() && n[1..].starts_with(&q[1..])
        || !n.is_empty() && n[1..].starts_with(q)
        || q.len() > 1 && n.len() > 1 && q[0] == n[1] && q[1] == n[0] && n[2..].starts_with(&q[2..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(q: &str, names: &[&'a str]) -> Option<&'a str> {
        let mut f = Fuzzy::new(q);
        names
            .iter()
            .filter_map(|n| f.score(n).map(|s| (s, *n)))
            .max_by_key(|(s, _)| *s)
            .map(|(_, n)| n)
    }

    #[test]
    fn finds_by_initials_and_gaps() {
        let apps = ["Visual Studio Code", "Bloc-notes", "Paramètres", "Firefox"];
        assert_eq!(best("vsc", &apps), Some("Visual Studio Code"));
        assert_eq!(best("frfx", &apps), Some("Firefox"));
        assert_eq!(best("parametres", &apps), Some("Paramètres"));
        assert_eq!(best("zzz", &apps), None);
    }

    #[test]
    fn one_typing_mistake_is_forgiven() {
        for (typed, name) in [
            ("firefxo", "Firefox"),
            ("ntoepad", "Notepad"),
            ("wrod", "Microsoft Word"),
            ("excell", "Excel"),
            ("parramet", "Paramètres"),
            ("cslcul", "Calculatrice"),
        ] {
            assert!(Fuzzy::new(typed).is_typo_of(name), "{typed}");
        }
        assert!(!Fuzzy::new("cslcil").is_typo_of("Calculatrice"));
        assert!(!Fuzzy::new("wod").is_typo_of("Word"));
        assert!(!Fuzzy::new("chat").is_typo_of("Word"));
    }

    #[test]
    fn exact_name_beats_longer_name() {
        assert_eq!(best("word", &["WordPad", "Word"]), Some("Word"));
    }

    #[test]
    fn blank_query_matches_nothing() {
        assert_eq!(best("  ", &["Word"]), None);
    }

    #[test]
    fn pattern_syntax_is_not_special() {
        assert_eq!(best("!word", &["Excel"]), None);
    }
}
