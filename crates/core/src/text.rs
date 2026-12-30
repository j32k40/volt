//! Repli de texte pour la recherche et affichage sûr des noms hostiles.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Ajoute à `out` la forme de recherche de `s` : minuscules, sans accents.
pub fn fold_into(s: &str, out: &mut String) {
    if s.is_ascii() {
        out.extend(s.chars().map(|c| c.to_ascii_lowercase()));
        return;
    }
    for c in s.nfd().filter(|c| !is_combining_mark(*c)) {
        match c {
            'œ' | 'Œ' => out.push_str("oe"),
            'æ' | 'Æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            _ => out.extend(c.to_lowercase()),
        }
    }
}

pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    fold_into(s, &mut out);
    out
}

/// Caractères invisibles ou capables d'inverser l'ordre de lecture.
fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Rend visibles les caractères trompeurs, pour qu'un `exe` ne passe pas pour
/// un `txt`. Le chemin d'origine reste celui utilisé pour ouvrir le fichier.
pub fn display_safe(s: &str) -> String {
    if !s.chars().any(is_deceptive) {
        return s.to_owned();
    }
    s.chars()
        .map(|c| if is_deceptive(c) { '\u{FFFD}' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_case_and_accents() {
        assert_eq!(fold("Éléphant À Ça"), "elephant a ca");
        assert_eq!(fold("README.MD"), "readme.md");
        assert_eq!(fold("Cœur Straße"), "coeur strasse");
        assert_eq!(fold("e\u{301}te\u{301}"), "ete");
    }

    #[test]
    fn bidi_override_is_made_visible() {
        assert_eq!(display_safe("photo\u{202E}txt.exe"), "photo\u{FFFD}txt.exe");
        assert_eq!(display_safe("a\nb\u{0}c"), "a\u{FFFD}b\u{FFFD}c");
        assert_eq!(display_safe("été 日本.txt"), "été 日本.txt");
    }
}
