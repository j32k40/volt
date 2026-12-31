//! Coupe un texte en passages assez courts pour être compris d'un seul tenant.

use std::ops::Range;

/// Taille visée, en octets : environ 200 mots, sous la limite des petits modèles.
const MAX: usize = 1_000;
/// Un passage plus court dit trop peu de choses, sauf en fin de texte.
const MIN: usize = 400;
/// Environ 60 pages. Le reste d'un très long document n'est trouvé que par ses mots.
pub const MAX_PASSAGES: usize = 200;

/// Positions des passages dans `text`, sans les espaces qui les entourent.
pub fn split(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < text.len() && out.len() < MAX_PASSAGES {
        let rest = &text[from..];
        let end = from + cut(rest);
        let part = &text[from..end];
        let start = from + (part.len() - part.trim_start().len());
        let stop = from + part.trim_end().len();
        // Des chiffres ou des signes seuls n'ont pas de sens à comparer.
        if start < stop && text[start..stop].chars().any(char::is_alphabetic) {
            out.push(start..stop);
        }
        from = end;
    }
    out
}

/// Longueur du premier passage : jusqu'à la meilleure coupure entre `MIN` et `MAX`.
fn cut(text: &str) -> usize {
    if text.len() <= MAX {
        return text.len();
    }
    let max = text.floor_char_boundary(MAX);
    let window = &text[..max];
    let after = |found: Option<usize>, len: usize| found.map(|i| i + len).filter(|i| *i >= MIN);
    let sentence = window
        .char_indices()
        .rev()
        .find(|(i, c)| {
            matches!(c, '.' | '!' | '?' | '…')
                && window[i + c.len_utf8()..].starts_with(char::is_whitespace)
        })
        .map(|(i, c)| i + c.len_utf8());
    after(window.rfind("\n\n"), 2)
        .or_else(|| after(sentence, 0))
        .or_else(|| after(window.rfind('\n'), 1))
        .or_else(|| after(window.rfind(' '), 1))
        .unwrap_or(max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_one_trimmed_passage() {
        assert_eq!(split("  Bonjour à tous.\n"), vec![2..18]);
        assert!(split("").is_empty());
        assert!(split(" \n\t ").is_empty());
        assert!(split("12 345, 67 %").is_empty());
    }

    #[test]
    fn cuts_at_paragraphs_then_sentences() {
        let paragraph = "Une phrase assez longue pour compter. ".repeat(16);
        let text = format!("{paragraph}\n\n{paragraph}");
        let parts = split(&text);
        assert_eq!(parts.len(), 2);
        assert_eq!(&text[parts[0].clone()], paragraph.trim());
        assert_eq!(&text[parts[1].clone()], paragraph.trim());

        let text = "Une phrase assez longue pour compter. ".repeat(60);
        for part in split(&text) {
            assert!(text[part].ends_with("compter."));
        }
    }

    #[test]
    fn covers_everything_even_without_spaces() {
        for text in ["é".repeat(5_000), "漢字".repeat(2_000), "a".repeat(1_001)] {
            let parts = split(&text);
            assert!(parts.iter().all(|p| p.len() <= MAX));
            assert_eq!(parts.iter().map(|p| p.len()).sum::<usize>(), text.len());
        }
    }

    #[test]
    fn a_huge_text_is_limited() {
        assert_eq!(split(&"mot ".repeat(500_000)).len(), MAX_PASSAGES);
    }
}
