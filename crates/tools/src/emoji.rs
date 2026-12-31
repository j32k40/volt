//! Emojis, cherchés par leur nom et leurs mots-clés en français et en anglais.
//!
//! Les noms viennent du CLDR d'Unicode (voir `data/LICENCES.md`).

use crate::{Act, Context, Line};
use volt_core::lang::Lang;
use volt_core::text::fold;

/// Emoji, nom français, nom anglais, mots-clés.
const DATA: &str = include_str!("../data/emoji.tsv");
const MAX: usize = 40;

pub fn search(text: &str, context: &Context) -> Vec<Line> {
    let query = fold(text);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u32, Line)> = DATA
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (emoji, fr, en) = (parts.next()?, parts.next()?, parts.next()?);
            let names = [fold(fr), fold(en)];
            let more = fold(parts.next().unwrap_or(""));
            // 0 : nom exact ; 1 : début du nom ; 2 : mot du nom ; 3 : mot-clé.
            let begins = |text: &str, w: &str| {
                text.split(|c: char| !c.is_alphanumeric())
                    .any(|t| t.starts_with(w))
            };
            let rank = if names.contains(&query) {
                0
            } else if names.iter().any(|n| n.starts_with(&query)) {
                1
            } else if names.iter().any(|n| words.iter().all(|w| begins(n, w))) {
                2
            } else if words
                .iter()
                .all(|w| begins(&more, w) || names.iter().any(|n| begins(n, w)))
            {
                3
            } else {
                return None;
            };
            let name = match context.lang {
                Lang::Fr => fr,
                Lang::En => en,
            };
            let line = Line {
                title: name.into(),
                subtitle: String::new(),
                act: Act::Paste(emoji.into()),
                swatch: None,
                emoji: Some(emoji),
            };
            Some((rank, line))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().take(MAX).map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::context;

    #[test]
    fn finds_in_both_languages() {
        let ask = |text: &str| -> Vec<&str> {
            let found = search(text, &context());
            found.into_iter().filter_map(|l| l.emoji).collect()
        };
        assert_eq!(ask("fusée")[0], "🚀");
        assert_eq!(ask("rocket")[0], "🚀");
        assert!(ask("coeur rouge")[0].starts_with('❤'));
        assert!(ask("anniversaire").contains(&"🎂"));
        assert!(ask("zzzzzz").is_empty());
        assert_eq!(ask("visage").len(), 40);
    }
}
