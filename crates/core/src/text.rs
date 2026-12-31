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
            '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{180E}'
            | '\u{2800}' | '\u{3164}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Rend visibles les caractères trompeurs, pour qu'un `exe` ne passe pas pour
/// un `txt`. Le chemin d'origine reste celui utilisé pour ouvrir le fichier.
///
/// Une suite d'espaces est réduite à un seul : elle pousserait l'extension hors de vue.
pub fn display_safe(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            _ if is_deceptive(c) => out.push('\u{FFFD}'),
            _ if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Coupe au milieu, pour garder visibles le début et l'extension d'un nom.
pub fn shorten(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.to_owned();
    }
    let end = max / 3;
    let start = max - end - 1;
    let mut out: String = s.chars().take(start).collect();
    out.push('…');
    out.extend(s.chars().skip(count - end));
    out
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
        let hidden = format!("facture.pdf{}.exe", " \u{A0}".repeat(50));
        assert_eq!(display_safe(&hidden), "facture.pdf .exe");
        assert_eq!(display_safe("a\u{3164}b\u{E0041}"), "a\u{FFFD}b\u{FFFD}");
    }

    #[test]
    fn long_names_keep_their_extension() {
        assert_eq!(shorten("été.txt", 7), "été.txt");
        assert_eq!(shorten("abcdefghijklm.exe", 12), "abcdefg….exe");
        assert_eq!(shorten(&"é".repeat(300), 60).chars().count(), 60);
    }
}
