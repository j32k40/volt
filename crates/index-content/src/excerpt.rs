//! Passage à montrer autour du premier mot trouvé.

use volt_core::text::{display_safe, fold};

const BEFORE: usize = 40;
const AFTER: usize = 110;

/// `words` sont repliés ; un mot du texte convient s'il commence par l'un d'eux.
pub fn around(text: &str, words: &[String]) -> Option<String> {
    let at = find_word(text, words)?;
    let start = text[..at]
        .char_indices()
        .rev()
        .take(BEFORE)
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .nth(AFTER)
        .map_or(text.len(), |(i, _)| at + i);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    let clean: Vec<&str> = text[start..end].split_whitespace().collect();
    out.push_str(&display_safe(&clean.join(" ")));
    if end < text.len() {
        out.push('…');
    }
    Some(out)
}

/// Début d'un passage trouvé par son sens : aucun mot précis n'est à montrer.
pub fn start_of(passage: &str) -> String {
    let words: Vec<&str> = passage.split_whitespace().collect();
    volt_core::text::shorten(&display_safe(&words.join(" ")), BEFORE + AFTER)
}

fn find_word(text: &str, words: &[String]) -> Option<usize> {
    // Replier un mot alloue de la mémoire : la plupart sont écartés avant, sur leur
    // première lettre, quand elle est sans accent des deux côtés.
    let firsts: Vec<char> = words.iter().filter_map(|w| w.chars().next()).collect();
    let may_match = |c: char| {
        !c.is_ascii()
            || firsts
                .iter()
                .any(|f| !f.is_ascii() || *f == c.to_ascii_lowercase())
    };
    let mut start = None;
    // L'espace ajouté clôt le dernier mot.
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(from)) => {
                let word = &text[from..i];
                if word.chars().next().is_some_and(may_match) {
                    let word = fold(word);
                    if words.iter().any(|w| word.starts_with(w.as_str())) {
                        return Some(from);
                    }
                }
                start = None;
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_passage() {
        let text = format!(
            "{} Le Résumé\n\n du projet {}",
            "avant ".repeat(50),
            "après ".repeat(50)
        );
        let e = around(&text, &["resume".into()]).unwrap();
        assert!(e.starts_with('…') && e.ends_with('…'), "{e}");
        assert!(e.contains("Le Résumé du projet après"), "{e}");
        assert!(e.chars().count() <= BEFORE + AFTER + 2);
        assert_eq!(around("fin", &["fin".into()]).as_deref(), Some("fin"));
        assert_eq!(around("infini", &["fin".into()]), None);
    }
}
