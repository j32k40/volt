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

/// Ce qui annonce un secret, sans majuscules ni accents.
const LABELS: &[&str] = &[
    "access key",
    "access_key",
    "api key",
    "api_key",
    "apikey",
    "cle api",
    "cle de recuperation",
    "cle secrete",
    "code de recuperation",
    "code pin",
    "code secret",
    "contrasena",
    "kennwort",
    "mdp",
    "mot de passe",
    "motdepasse",
    "mots de passe",
    "pass",
    "passcode",
    "passphrase",
    "passwd",
    "password",
    "passwort",
    "phrase secrete",
    "pin",
    "private key",
    "pwd",
    "recovery key",
    "secret",
    "token",
];

/// Ces annonces comptent aussi collées à un autre mot, comme « clientSecret ».
const GLUED: &[&str] = &[
    "apikey",
    "passphrase",
    "passwd",
    "password",
    "secret",
    "token",
];

/// Un code à usage unique est souvent copié avec la phrase qui l'annonce.
const CODE_WORDS: &[&str] = &["code", "otp", "2fa", "pin"];

pub fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    let words = || text.split(is_separator).filter(|w| !w.is_empty());
    // Une paire « identifiant, mot de passe », sans rien qui l'annonce.
    let few = words().nth(3).is_none();
    let alone = words().nth(1).is_none();
    text.contains("PRIVATE KEY")
        || text.to_ascii_lowercase().contains("otpauth://")
        || text.contains("hooks.slack.com/services/")
        || has_labelled(text)
        || has_login_option(text)
        || has_number(text)
        || words().any(|word| {
            word.split(['/', ':', '@']).any(is_token)
                || is_random(word)
                || (few && is_single_secret(word, if alone { 6 } else { 8 }))
        })
}

fn is_separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '<' | '>')
}

fn is_token(word: &str) -> bool {
    word.split('=')
        .any(|part| part.len() >= 16 && TOKENS.iter().any(|t| part.starts_with(t)))
}

/// « Mot de passe : … », même au milieu d'un texte, avec la valeur sur la même ligne ou la
/// suivante, ou « le mot de passe est … » suivi d'un mot qui n'est pas ordinaire.
fn has_labelled(text: &str) -> bool {
    let lines = text.lines().map(crate::text::fold);
    let mut lines = lines.filter(|l| !l.trim().is_empty()).peekable();
    while let Some(line) = lines.next() {
        let next = lines.peek().is_some();
        let found = |label: &&str| {
            line.match_indices(*label).any(|(at, _)| {
                let (before, after) = (&line[..at], &line[at + label.len()..]);
                announces(label, before, after, next)
            })
        };
        if LABELS.iter().any(found) {
            return true;
        }
    }
    false
}

/// `next` dit si une ligne non vide suit.
fn announces(label: &str, before: &str, after: &str, next: bool) -> bool {
    /// Entre l'annonce et « : » : au-delà, c'est une phrase. Ne pas lire plus loin garde
    /// aussi l'analyse rapide sur une très longue ligne.
    const NEAR: usize = 30;
    let after = after.strip_prefix('s').unwrap_or(after);
    if after.starts_with(char::is_alphanumeric) {
        return false;
    }
    let is_mark = |c: char| matches!(c, ':' | '=' | '>' | '\t');
    if before.ends_with(char::is_alphanumeric) {
        let after = after.trim_start_matches(['"', '\'', ' ']);
        return GLUED.contains(&label) && after.starts_with(is_mark);
    }
    let near = |count| match after.char_indices().nth(count) {
        Some((end, _)) => &after[..end],
        None => after,
    };
    if let Some(at) = near(NEAR).find(is_mark) {
        return next || !after[at + 1..].trim_start().is_empty();
    }
    let alone = |s: &str| !s.contains(char::is_alphanumeric);
    if alone(before) && alone(near(NEAR)) {
        return next;
    }
    // « password tournesol », « --password tournesol », « login zoe password tournesol ».
    let mut values = near(2 * NEAR).split(is_separator).filter(|w| !w.is_empty());
    let short = alone(before) && values.clone().nth(2).is_none();
    let start = before.char_indices().rev().nth(2 * NEAR);
    let just_before = &before[start.map_or(0, |(at, _)| at)..];
    let option = before.ends_with("--") || just_before.contains("login ");
    short || option || values.any(is_unusual)
}

/// Mot d'au moins quatre caractères qui mêle des lettres à des chiffres ou à des signes.
fn is_unusual(word: &str) -> bool {
    let word = word.trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ':'));
    let odd = |c: char| c.is_numeric() || is_strong_symbol(c);
    word.chars().count() >= 4 && word.contains(odd) && word.contains(char::is_alphabetic)
}

fn is_strong_symbol(c: char) -> bool {
    "!#$%&*+=?@^~§£".contains(c)
}

/// « curl -u nom:secret ».
fn has_login_option(text: &str) -> bool {
    let mut words = text.split_whitespace();
    words.any(|w| matches!(w, "-u" | "--user"))
        && words
            .next()
            .is_some_and(|w| w.contains(':') && !w.contains("://"))
}

/// Code à usage unique, carte bancaire ou clé de récupération de Windows.
fn has_number(text: &str) -> bool {
    let is_gap = |c: char| matches!(c, ' ' | '-' | '\u{a0}' | '\u{202f}');
    let alone = text.chars().all(|c| c.is_ascii_digit() || is_gap(c));
    let digits = text.chars().filter(char::is_ascii_digit).count();
    if alone && (6..=8).contains(&digits) {
        return true;
    }
    text.lines().any(|line| {
        let folded = crate::text::fold(line);
        let mut words = folded.split(|c: char| !c.is_alphanumeric());
        let announced = words.any(|w| CODE_WORDS.contains(&w));
        line.split(|c: char| !c.is_ascii_digit() && !is_gap(c))
            .any(|run| {
                let groups: Vec<&str> = run.split(is_gap).filter(|g| !g.is_empty()).collect();
                let sizes: Vec<usize> = groups.iter().map(|g| g.len()).collect();
                let code = announced
                    && (sizes.iter().any(|n| (4..=8).contains(n))
                        || sizes.windows(2).any(|w| w == [3, 3]));
                let recovery = sizes.windows(6).any(|w| w == [6; 6]);
                let card = |shape: &[usize]| {
                    sizes
                        .windows(shape.len())
                        .position(|w| w == shape)
                        .is_some_and(|at| is_card(&groups[at..at + shape.len()].concat()))
                };
                let whole = groups
                    .iter()
                    .any(|g| (13..=19).contains(&g.len()) && is_card(g));
                code || recovery || whole || card(&[4; 4]) || card(&[4, 6, 5])
            })
    })
}

/// Clé de contrôle des cartes bancaires (Luhn).
fn is_card(digits: &str) -> bool {
    let digits: Vec<u32> = digits.chars().filter_map(|c| c.to_digit(10)).collect();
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

/// Mot qui ne peut guère être qu'un secret, même au milieu d'un texte.
fn is_random(word: &str) -> bool {
    if let Some((_, rest)) = word.split_once("://") {
        return address_has_secret(rest);
    }
    if is_path(word) || is_email(word) {
        return false;
    }
    let word = word.trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ':'));
    let has = |kind: fn(char) -> bool| word.chars().any(kind);
    let symbol = has(is_strong_symbol);
    let mixed = has(char::is_lowercase) && has(char::is_uppercase) && has(char::is_numeric);
    let joined = word.chars().filter(char::is_ascii_alphanumeric).count();
    (word.chars().count() >= 8 && mixed && symbol) || (joined >= 32 && letters_and_digits(word))
}

/// Mot copié seul ou presque : lettres et chiffres mêlés, ou trois genres de caractères.
fn is_single_secret(word: &str, shortest: usize) -> bool {
    let len = word.chars().count();
    if !(shortest..=256).contains(&len) || word.contains("://") || is_path(word) || is_email(word) {
        return false;
    }
    let has = |kind: fn(char) -> bool| word.chars().any(kind);
    // Ces signes relient aussi les mots d'un nom ou d'un programme.
    let symbol = has(|c| {
        !c.is_alphanumeric() && !matches!(c, '-' | '_' | '.' | ':' | '(' | ')' | '/' | '\\')
    });
    letters_and_digits(word) || symbol && has(char::is_lowercase) && has(char::is_uppercase)
}

fn letters_and_digits(word: &str) -> bool {
    word.contains(char::is_numeric) && word.contains(char::is_alphabetic)
}

/// Mot de passe avant l'hôte, ou jeton dans le chemin ou après « ? ».
fn address_has_secret(rest: &str) -> bool {
    let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, rest) = rest.split_at(at);
    // Un mot d'un titre d'article n'a pas seize lettres et chiffres mêlés.
    host.contains('@')
        || rest
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part.len() >= 16 && letters_and_digits(part))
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
            "soleil2024",
            "motdepasse1",
            "JBSWY3DPEHPK3PXP",
            "a1b2c-3d4e5",
            "G-482913",
            "123456-234567-345678-456789-567890-678901-789012-890123",
            "secret: c2VjcmV0cGFzcw==",
            "client_secret = Zm9vYmFyYmF6cXV4==",
            "Mot de passe :\ntournesol",
            "Mot de passe\ttournesol",
            "pass: tournesol",
            "Clé API : tournesol",
            "code PIN : 4821",
            "Votre code de vérification est 482913.",
            "Code : 482 913",
            "zoe@example.com\nxK9#mQ2$vL",
            "zoe@example.com Soleil2024",
            "Bonjour, voici ce que tu as demandé : xK9#mQ2$vL, à bientôt",
            "git clone https://ghp_16C7e42F292c6912E7710c838347Ae178B4a@github.com/x/y.git",
            "psql postgres://zoe:tournesol@db.example.com/base puis la suite du texte",
            "https://example.com/reset/9f86d081884c7d659a2feaa0c55ad015",
            "https://hooks.slack.com/services/T00000000/B00000000/XXXXXXXXXXXXXXXX",
            "4970 1000 0000 0154 12/27 123",
            "4970\u{a0}1000\u{a0}0000\u{a0}0154",
            "Le mot de passe est Soleil2024",
            "Voici le mot de passe du wifi Soleil2024 pour demain",
            "Mot de passe\ntournesol",
            "Password\n\nhunter2",
            "Mots de passe : tournesol, azerty",
            "passwords: tournesol",
            "<password>tournesol</password>",
            "\"clientSecret\": \"tournesol\"",
            "userPassword: tournesol",
            "mysql -u root --password tournesol",
            "curl -u zoe:tournesol https://example.com/",
            "machine example.com login zoe password tournesol",
            "password hunter2",
            "mdp tournesol",
            "hunter2",
            "azerty1",
            "Code d'accès : 4821A",
            "Votre code est 4821",
        ] {
            assert!(looks_secret(secret), "{secret}");
        }
    }

    #[test]
    fn a_long_line_of_labels_is_read_quickly() {
        let start = std::time::Instant::now();
        for word in ["pin ", "mdp, ", "pass "] {
            looks_secret(&word.repeat(100_000 / word.len()));
            looks_secret(&"xsecret".repeat(100_000 / 7));
        }
        // Large, pour une machine lente : l'ancienne analyse prenait plusieurs secondes.
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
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
            "Aujourd'hui, c'est-à-dire le 3 mai, S'il-vous-plaît !",
            "https://example.com/blog/mon-article-de-2024-sur-les-chats",
            "Passer par la rue du Token, puis à gauche",
            "Le rapport de 2024 est dans Rapport_2024.pdf, à relire",
            "fn main() { println!(\"Bonjour\"); } // exemple numéro 12",
            "Réunion salle 204, étage 3, le 12/05/2025 à 14:30",
            "J'ai oublié mon mot de passe, peux-tu m'aider ?",
            "Il passe par Lyon, et les passagers attendent.",
            "Une épingle (pin en anglais) tient le papier.",
            "B2",
        ] {
            assert!(!looks_secret(text), "{text}");
        }
    }
}
