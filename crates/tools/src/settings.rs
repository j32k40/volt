//! Pages des Paramètres de Windows et du Panneau de configuration.
//!
//! La liste vient de Flow Launcher (voir `data/LICENCES.md`), relue et corrigée.

use volt_core::lang::Lang;
use volt_core::text::fold;

/// Nom français, nom anglais, page, mots-clés.
const DATA: &str = include_str!("../data/settings.tsv");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub name: &'static str,
    /// `ms-settings:…` ou `control:…`.
    pub target: &'static str,
}

/// Pages dont chaque mot de `query` commence un mot du nom ou des mots-clés, les plus
/// courts d'abord.
pub fn search(query: &str, lang: Lang, limit: usize) -> Vec<Page> {
    let query = fold(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let begins = |text: &str, w: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|t| t.starts_with(w))
    };
    let mut found: Vec<(u32, usize, Page)> = DATA
        .lines()
        .filter_map(|line| {
            let parts: Vec<&'static str> = line.split('\t').collect();
            let [fr, en, target, more] = parts[..] else {
                return None;
            };
            let names = [fold(fr), fold(en)];
            let named = names.iter().any(|n| words.iter().all(|w| begins(n, w)));
            let rank = if names.iter().any(|n| n.starts_with(&query)) {
                0
            } else if named {
                1
            } else {
                let more = fold(more);
                let anywhere = |w: &&str| names.iter().any(|n| begins(n, w)) || begins(&more, w);
                words.iter().all(anywhere).then_some(2)?
            };
            let name = match lang {
                Lang::Fr => fr,
                Lang::En => en,
            };
            Some((rank, name.len(), Page { name, target }))
        })
        .collect();
    found.sort_by_key(|(rank, len, _)| (*rank, *len));
    found.into_iter().take(limit).map(|(.., p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pages_by_name_or_keyword() {
        let first = |q| search(q, Lang::Fr, 5)[0].target;
        assert_eq!(first("bluetooth"), "ms-settings:bluetooth");
        assert_eq!(first("écran"), "ms-settings:display");
        assert_eq!(first("désinstaller"), "ms-settings:appsfeatures");
        assert_eq!(first("wallpaper"), "ms-settings:personalization-background");
        assert!(search("", Lang::Fr, 5).is_empty());
        assert!(search("zzz", Lang::Fr, 5).is_empty());
    }

    #[test]
    fn every_page_has_a_safe_target() {
        for line in DATA.lines() {
            let parts: Vec<_> = line.split('\t').collect();
            assert_eq!(parts.len(), 4, "{line}");
            let (kind, page) = parts[2].split_once(':').unwrap();
            assert!(["ms-settings", "control"].contains(&kind), "{line}");
            let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
            assert!(!page.is_empty() && page.chars().all(plain), "{line}");
        }
    }
}
