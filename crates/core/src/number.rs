//! Nombres tels qu'on les écrit : « 1 234,5 », « 1,234.5 ».

use crate::lang::Lang;

/// Lit un nombre positif au début de `chars` et donne sa forme pour `parse`, avec le
/// nombre de caractères lus. La virgule suivie de trois chiffres sépare les milliers en
/// anglais, et la partie décimale en français.
pub fn read(chars: &[char], lang: Lang) -> Option<(String, usize)> {
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let mut text = String::new();
    let mut at = 0;
    while digit(at) {
        text.push(chars[at]);
        at += 1;
    }
    let grouped = |at: usize| {
        let separator = match chars.get(at) {
            Some(' ' | '\u{A0}' | '\u{202F}') => true,
            Some(',') => lang == Lang::En,
            _ => false,
        };
        separator && (1..=3).all(|n| digit(at + n)) && !digit(at + 4)
    };
    if (1..=3).contains(&at) && !text.starts_with('0') {
        while grouped(at) {
            text.extend(&chars[at + 1..at + 4]);
            at += 4;
        }
    }
    if matches!(chars.get(at), Some('.' | ',')) {
        text.push('.');
        at += 1;
        while digit(at) {
            text.push(chars[at]);
            at += 1;
        }
    }
    text.contains(|c: char| c.is_ascii_digit())
        .then_some((text, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators_depend_on_the_language() {
        let read = |s: &str, lang| read(&s.chars().collect::<Vec<_>>(), lang);
        for (input, fr, en) in [
            ("1,000", ("1.000", 5), ("1000", 5)),
            ("1,5", ("1.5", 3), ("1.5", 3)),
            ("0,125", ("0.125", 5), ("0.125", 5)),
            ("1 234 567,8 km", ("1234567.8", 11), ("1234567.8", 11)),
            ("1,234.5", ("1.234", 5), ("1234.5", 7)),
            ("12 34", ("12", 2), ("12", 2)),
            ("2024 100", ("2024", 4), ("2024", 4)),
            (".5", (".5", 2), (".5", 2)),
        ] {
            assert_eq!(read(input, Lang::Fr), Some((fr.0.into(), fr.1)), "{input}");
            assert_eq!(read(input, Lang::En), Some((en.0.into(), en.1)), "{input}");
        }
        assert_eq!(read(".", Lang::Fr), None);
        assert_eq!(read("", Lang::Fr), None);
    }
}
