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
