//! Petites transformations de texte.

use crate::{Context, Line};
use volt_core::text::fold;

pub fn case(text: &str, context: &Context) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let capital = |word: &str| {
        let mut chars = word.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    };
    let lower = text.to_lowercase();
    let title: Vec<String> = lower.split(' ').map(capital).collect();
    let plain = fold(text);
    let words: Vec<&str> = plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut lines = vec![
        Line::copy(text.to_uppercase(), context.say("Majuscules", "Upper case")),
        Line::copy(lower.clone(), context.say("Minuscules", "Lower case")),
        Line::copy(capital(&lower), context.say("Phrase", "Sentence")),
        Line::copy(title.join(" "), context.say("Titre", "Title")),
    ];
    if !words.is_empty() {
        let camel: String = words.iter().map(|w| capital(w)).collect();
        lines.push(Line::copy(words.join("-"), "kebab-case"));
        lines.push(Line::copy(words.join("_"), "snake_case"));
        lines.push(Line::copy(camel, "PascalCase"));
    }
    lines
}

pub fn count(text: &str, context: &Context) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let chars = text.chars().count();
    let solid = text.chars().filter(|c| !c.is_whitespace()).count();
    vec![
        Line::copy(
            text.split_whitespace().count().to_string(),
            context.say("Mots", "Words"),
        ),
        Line::copy(chars.to_string(), context.say("Caractères", "Characters")),
        Line::copy(
            solid.to_string(),
            context.say("Caractères sans les espaces", "Characters without spaces"),
        ),
    ]
}

const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum.";

pub fn lorem(text: &str, context: &Context) -> Vec<Line> {
    let count = match text {
        "" => 1,
        _ => match text.parse::<usize>() {
            Ok(n) if (1..=50).contains(&n) => n,
            _ => return Vec::new(),
        },
    };
    let about = context.say("paragraphe(s)", "paragraph(s)");
    let mut line = Line::copy(vec![LOREM; count].join("\n\n"), format!("{count} {about}"));
    line.title = LOREM[..60].into();
    vec![line]
}

pub fn character(text: &str, _: &Context) -> Vec<Line> {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .take(12)
        .map(|c| {
            let code = u32::from(c);
            let bytes: Vec<String> = c
                .encode_utf8(&mut [0; 4])
                .bytes()
                .map(|b| format!("{b:02X}"))
                .collect();
            Line::copy(
                format!("U+{code:04X}"),
                format!("{c}   &#{code};   UTF-8 {}", bytes.join(" ")),
            )
        })
        .collect()
}

const ROMAN: [(u32, &str); 13] = [
    (1000, "M"),
    (900, "CM"),
    (500, "D"),
    (400, "CD"),
    (100, "C"),
    (90, "XC"),
    (50, "L"),
    (40, "XL"),
    (10, "X"),
    (9, "IX"),
    (5, "V"),
    (4, "IV"),
    (1, "I"),
];

fn to_roman(mut n: u32) -> String {
    let mut out = String::new();
    for (value, sign) in ROMAN {
        while n >= value {
            out.push_str(sign);
            n -= value;
        }
    }
    out
}

pub fn roman(text: &str, _: &Context) -> Vec<Line> {
    if let Ok(n) = text.parse::<u32>() {
        return match n {
            1..=3999 => vec![Line::copy(to_roman(n), text)],
            _ => Vec::new(),
        };
    }
    let wanted = text.to_uppercase();
    // Seule l'écriture correcte est acceptée : « IIII » ne l'est pas.
    let found = (1..=3999).find(|n| to_roman(*n) == wanted);
    found
        .map(|n| Line::copy(n.to_string(), wanted.clone()))
        .into_iter()
        .collect()
}

pub fn kaomoji(text: &str, context: &Context) -> Vec<Line> {
    let wanted = fold(text);
    FACES
        .iter()
        .filter(|(_, fr, en)| fold(fr).contains(&wanted) || en.contains(&wanted))
        .map(|(face, fr, en)| Line {
            act: crate::Act::Paste((*face).into()),
            ..Line::copy(*face, context.say(fr, en))
        })
        .collect()
}

const FACES: &[(&str, &str, &str)] = &[
    (r"¯\_(ツ)_/¯", "Haussement d’épaules", "shrug"),
    ("(╯°□°)╯︵ ┻━┻", "Table renversée", "table flip"),
    ("┬─┬ノ( º _ ºノ)", "Table remise en place", "table back"),
    ("ʕ•ᴥ•ʔ", "Ours", "bear"),
    ("( ͡° ͜ʖ ͡°)", "Air malicieux", "smirk"),
    ("(•_•)", "Neutre", "neutral"),
    ("( •_•)>⌐■-■", "Lunettes de soleil", "sunglasses"),
    ("(ಥ﹏ಥ)", "En larmes", "crying"),
    ("ಠ_ಠ", "Désapprobation", "disapproval"),
    ("(づ｡◕‿‿◕｡)づ", "Câlin", "hug"),
    ("♪~ ᕕ(ᐛ)ᕗ", "Joyeux", "happy"),
    ("(ง'̀-'́)ง", "Prêt à se battre", "fight"),
    ("(´･ω･`)", "Triste", "sad"),
    ("ヽ(•‿•)ノ", "Fête", "party"),
];

#[cfg(test)]
mod tests {
    use crate::tests::ask;

    #[test]
    fn cases() {
        assert_eq!(
            ask("casse École d'Été"),
            [
                "ÉCOLE D'ÉTÉ",
                "école d'été",
                "École d'été",
                "École D'été",
                "ecole-d-ete",
                "ecole_d_ete",
                "EcoleDEte"
            ]
        );
    }

    #[test]
    fn counts_codes_and_numerals() {
        assert_eq!(ask("compter un  été"), ["2", "7", "5"]);
        assert_eq!(ask("unicode é🚀"), ["U+00E9", "U+1F680"]);
        assert_eq!(ask("romain 2026"), ["MMXXVI"]);
        assert_eq!(ask("romain mcmxciv"), ["1994"]);
        assert!(ask("romain IIII").is_empty());
        assert!(ask("romain 4000").is_empty());
        assert_eq!(ask("kaomoji table").len(), 2);
    }
}
