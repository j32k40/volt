//! Reconnaît un texte copié qui ressemble à un secret, pour ne jamais le retenir.
//!
//! Volontairement large : oublier à tort un texte ordinaire est sans gravité.

/// Débuts de jetons d'accès courants.
const TOKENS: &[&str] = &[
    "AIza",
    "AKIA",
    "ASIA",
    "eyJ",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "npm_",
    "pypi-",
    "sk-",
    "sk_live_",
    "rk_live_",
    "xoxb-",
    "xoxp-",
    "AGE-SECRET-KEY-",
];

/// Ce qui annonce un secret, avant « : » ou « = ».
const LABELS: &[&str] = &[
    "api key",
    "api_key",
    "apikey",
    "code secret",
    "mdp",
    "mot de passe",
    "passphrase",
    "password",
    "passwd",
    "phrase secrete",
    "pwd",
    "secret",
    "token",
];

pub fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    text.contains("PRIVATE KEY")
        || text.to_ascii_lowercase().contains("otpauth://")
        || text.split(is_separator).any(is_token)
        || text.lines().any(is_labelled)
        || is_number(text)
        || is_single_secret(text)
}

fn is_separator(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '=' | ',' | ';' | '(' | ')' | '<' | '>'
        )
}

fn is_token(word: &str) -> bool {
    word.len() >= 16 && TOKENS.iter().any(|t| word.starts_with(t))
}

/// « Mot de passe : … », même au milieu d'un texte ou suivi d'une précision.
fn is_labelled(line: &str) -> bool {
    let line = crate::text::fold(line);
    let Some((before, after)) = line.rsplit_once([':', '=']) else {
        return false;
    };
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    !after.trim().is_empty()
        && LABELS.iter().any(|l| {
            before.match_indices(l).any(|(at, _)| {
                edge(before[..at].chars().next_back())
                    && edge(before[at + l.len()..].chars().next())
            })
        })
}

/// Code à usage unique, ou numéro de carte bancaire.
fn is_number(text: &str) -> bool {
    let digits: Vec<u32> = text.chars().filter_map(|c| c.to_digit(10)).collect();
    let only = text
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-'));
    only && match digits.len() {
        6..=8 => true,
        13..=19 => {
            let sum: u32 = digits
                .iter()
                .rev()
                .enumerate()
                .map(|(n, d)| match n % 2 {
                    0 => *d,
                    _ if d * 2 > 9 => d * 2 - 9,
                    _ => d * 2,
                })
                .sum();
            sum.is_multiple_of(10)
        }
        _ => false,
    }
}

/// Un seul mot qui mélange les genres de caractères, ou une longue suite de lettres et de
/// chiffres.
fn is_single_secret(word: &str) -> bool {
    let len = word.chars().count();
    if !(8..=256).contains(&len) || word.contains(char::is_whitespace) {
        return false;
    }
    if let Some((_, rest)) = word.split_once("://") {
        return address_has_secret(rest);
    }
    if is_path(word) || is_email(word) {
        return false;
    }
    let has = |kind: fn(char) -> bool| word.chars().any(kind);
    let digit = has(|c| c.is_numeric());
    // Ces signes relient aussi les mots d'un nom ou d'un programme.
    let symbol = has(|c| {
        !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | ':' | '(' | ')' | '/' | '\\')
    });
    let kinds = [
        has(char::is_lowercase),
        has(char::is_uppercase),
        digit,
        symbol,
    ];
    let kinds = kinds.into_iter().filter(|k| *k).count();
    let joined = word.chars().filter(|c| c.is_ascii_alphanumeric()).count();
    kinds >= 3 || (joined >= 32 && digit && has(char::is_alphabetic))
}

/// Mot de passe avant l'hôte, ou jeton après « ? ».
fn address_has_secret(rest: &str) -> bool {
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let query = rest.split_once(['?', '#']).map_or("", |(_, q)| q);
    host.contains('@') || query.split(['&', '=']).any(is_long_mix)
}

fn is_path(word: &str) -> bool {
    let drive = word.as_bytes().get(1..3).is_some_and(|b| b == b":\\");
    drive || word.starts_with("\\\\")
}

fn is_email(word: &str) -> bool {
    let Some((name, domain)) = word.split_once('@') else {
        return false;
    };
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    };
    let end = domain.rsplit_once('.').map_or("", |(_, end)| end);
    plain(name) && plain(domain) && end.len() >= 2 && end.chars().all(|c| c.is_ascii_lowercase())
}

/// Jeton glissé dans une adresse, comme un lien de connexion.
fn is_long_mix(part: &str) -> bool {
    part.len() >= 20
        && part.chars().any(|c| c.is_ascii_digit())
        && part.chars().any(char::is_alphabetic)
        && !part.contains(['+', '%', '.'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognized() {
        for secret in [
            "Soleil2024",
            "  xK9#mQ2$vL  ",
            "P@ssword!",
            "aB3_xY9-kk",
            "été-Hiver42",
            "4970 1000 0000 0154",
            "482913",
            "482 913",
            "ghp_16C7e42F292c6912E7710c838347Ae178B4a",
            "curl -H 'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc'",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3Blbn",
            "Mot de passe : tournesol",
            "wifi maison, mdp: tournesol",
            "DB_PASSWORD=tournesol",
            "Password (admin): tournesol",
            "otpauth://totp/Exemple?secret=JBSWY3DP",
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b",
            "550e8400-e29b-41d4-a716-446655440000",
            "https://zoe:tournesol@example.com/",
            "https://example.com/login?token=9f86d081884c7d659a2f",
        ] {
            assert!(looks_secret(secret), "{secret}");
        }
    }

    #[test]
    fn ordinary_texts_are_kept() {
        for text in [
            "",
            "bonjour",
            "Rendez-vous le 12 mars à 14 h 30, salle B2.",
            "zoe.martin@example.com",
            "https://example.com/Article-2024/page?id=42&lang=fr",
            r"C:\Users\Zoé\Documents\Rapport2024.pdf",
            "Config::from_toml",
            "1234",
            "01 23 45 67 89",
            "1 234 567,89 €",
            "Le mot de passe est à changer chaque année.",
            "let token = \n",
            "4970 1000 0000 0155",
        ] {
            assert!(!looks_secret(text), "{text}");
        }
    }
}
