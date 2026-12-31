//! Outils de développeur : bases, encodages, empreintes, JSON, codes HTTP.

use crate::{Context, Line};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use sha2::Digest;
use volt_core::text::fold;

pub fn base(text: &str, context: &Context) -> Vec<Line> {
    let clean: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '\u{202f}' | '\u{a0}'))
        .collect::<String>()
        .to_ascii_lowercase();
    let number = match clean.get(..2) {
        Some("0x") => u128::from_str_radix(&clean[2..], 16),
        Some("0b") => u128::from_str_radix(&clean[2..], 2),
        Some("0o") => u128::from_str_radix(&clean[2..], 8),
        _ => clean.parse(),
    };
    let Ok(n) = number else {
        return Vec::new();
    };
    vec![
        Line::copy(n.to_string(), context.say("Décimal", "Decimal")),
        Line::copy(
            format!("0x{n:X}"),
            context.say("Hexadécimal", "Hexadecimal"),
        ),
        Line::copy(format!("0b{n:b}"), context.say("Binaire", "Binary")),
        Line::copy(format!("0o{n:o}"), "Octal"),
    ]
}

pub fn base64(text: &str, context: &Context) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let bare = text.trim_end_matches('=');
    let decoded = STANDARD_NO_PAD
        .decode(bare)
        .or_else(|_| URL_SAFE_NO_PAD.decode(bare));
    if let Some(decoded) = decoded.ok().and_then(|b| String::from_utf8(b).ok())
        && !decoded.is_empty()
        && !decoded.contains(|c: char| c.is_control() && !c.is_whitespace())
    {
        lines.push(Line::copy(decoded, context.say("Décodé", "Decoded")));
    }
    lines.push(Line::copy(
        STANDARD.encode(text),
        context.say("Encodé", "Encoded"),
    ));
    lines
}

pub fn url(text: &str, context: &Context) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    if let Some(decoded) = decode_url(text).filter(|d| d != text) {
        lines.push(Line::copy(decoded, context.say("Décodé", "Decoded")));
    }
    let encoded = volt_core::web::encode(text);
    lines.push(Line::copy(encoded, context.say("Encodé", "Encoded")));
    lines
}

fn decode_url(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let digit = |b: Option<u8>| char::from(b?).to_digit(16);
                (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8
            }
            b'+' => b' ',
            other => other,
        });
    }
    String::from_utf8(out).ok()
}

pub fn hash(text: &str, _: &Context) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() };
    vec![
        Line::copy(hex(&sha2::Sha256::digest(text)), "SHA-256"),
        Line::copy(hex(&sha1::Sha1::digest(text)), "SHA-1"),
        Line::copy(hex(&md5::Md5::digest(text)), "MD5"),
    ]
}

const MAX_DEPTH: usize = 128;

/// Réécrit un JSON valide. Les valeurs sont recopiées telles quelles : un nombre à trente
/// chiffres les garde tous. `None` s'il est invalide.
fn reformat(text: &str, wide: bool) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let mut out = String::with_capacity(text.len());
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    let line = |out: &mut String, depth: usize| {
        if wide {
            out.push('\n');
            out.extend(std::iter::repeat_n("  ", depth));
        }
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => {
                quoted = true;
                out.push(c);
            }
            ' ' | '\t' | '\n' | '\r' => {}
            '{' | '[' => {
                out.push(c);
                while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
                if let Some(end) = chars.next_if(|c| matches!(c, '}' | ']')) {
                    out.push(end);
                } else if depth == MAX_DEPTH {
                    // La mise en forme grandirait avec le carré de la profondeur.
                    return None;
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' if wide => out.push_str(": "),
            _ => out.push(c),
        }
    }
    Some(out)
}

pub fn json(text: &str, context: &Context) -> Vec<Line> {
    let (Some(wide), Some(compact)) = (reformat(text, true), reformat(text, false)) else {
        return Vec::new();
    };
    let about = context.say(
        "Mis en forme, sur plusieurs lignes",
        "Formatted, on several lines",
    );
    vec![
        Line {
            act: crate::Act::Copy(wide),
            ..Line::copy(compact.clone(), about)
        },
        Line::copy(compact, context.say("Compact", "Compact")),
    ]
}

pub fn jwt(text: &str, context: &Context) -> Vec<Line> {
    let parts: Vec<&str> = text.split('.').collect();
    let [head, body, _] = parts[..] else {
        return Vec::new();
    };
    let read = |part: &str| -> Option<String> {
        let bytes = URL_SAFE_NO_PAD.decode(part.trim_end_matches('=')).ok()?;
        reformat(std::str::from_utf8(&bytes).ok()?, false)
    };
    let (Some(head), Some(body)) = (read(head), read(body)) else {
        return Vec::new();
    };
    vec![
        Line::copy(
            body,
            context.say(
                "Contenu. La signature n’est pas vérifiée",
                "Payload. The signature is not checked",
            ),
        ),
        Line::copy(head, context.say("En-tête", "Header")),
    ]
}

pub fn http(text: &str, context: &Context) -> Vec<Line> {
    let wanted = fold(text);
    CODES
        .iter()
        .filter(|(code, en, fr)| {
            let code = code.to_string();
            code.starts_with(&wanted) || fold(en).contains(&wanted) || fold(fr).contains(&wanted)
        })
        .take(20)
        .map(|(code, en, fr)| Line::copy(format!("{code} {en}"), context.say(fr, en)))
        .collect()
}

const CODES: &[(u16, &str, &str)] = &[
    (100, "Continue", "Continuer"),
    (101, "Switching Protocols", "Changement de protocole"),
    (200, "OK", "Réussi"),
    (201, "Created", "Créé"),
    (202, "Accepted", "Accepté, pas encore traité"),
    (204, "No Content", "Réussi, sans contenu"),
    (206, "Partial Content", "Contenu partiel"),
    (301, "Moved Permanently", "Déplacé définitivement"),
    (302, "Found", "Déplacé temporairement"),
    (303, "See Other", "Voir ailleurs"),
    (304, "Not Modified", "Non modifié"),
    (307, "Temporary Redirect", "Redirection temporaire"),
    (308, "Permanent Redirect", "Redirection définitive"),
    (400, "Bad Request", "Requête incorrecte"),
    (401, "Unauthorized", "Authentification nécessaire"),
    (402, "Payment Required", "Paiement nécessaire"),
    (403, "Forbidden", "Accès interdit"),
    (404, "Not Found", "Introuvable"),
    (405, "Method Not Allowed", "Méthode non autorisée"),
    (406, "Not Acceptable", "Format non acceptable"),
    (408, "Request Timeout", "Requête trop lente"),
    (409, "Conflict", "Conflit"),
    (410, "Gone", "Supprimé"),
    (411, "Length Required", "Longueur nécessaire"),
    (412, "Precondition Failed", "Condition non remplie"),
    (413, "Content Too Large", "Contenu trop grand"),
    (414, "URI Too Long", "Adresse trop longue"),
    (415, "Unsupported Media Type", "Type de contenu refusé"),
    (416, "Range Not Satisfiable", "Plage impossible"),
    (418, "I'm a teapot", "Je suis une théière"),
    (421, "Misdirected Request", "Mauvais serveur"),
    (422, "Unprocessable Content", "Contenu impossible à traiter"),
    (425, "Too Early", "Trop tôt"),
    (
        426,
        "Upgrade Required",
        "Changement de protocole nécessaire",
    ),
    (428, "Precondition Required", "Condition nécessaire"),
    (429, "Too Many Requests", "Trop de requêtes"),
    (
        431,
        "Request Header Fields Too Large",
        "En-têtes trop grands",
    ),
    (
        451,
        "Unavailable For Legal Reasons",
        "Indisponible pour raison légale",
    ),
    (500, "Internal Server Error", "Erreur interne du serveur"),
    (501, "Not Implemented", "Non pris en charge"),
    (502, "Bad Gateway", "Mauvaise réponse d’un autre serveur"),
    (503, "Service Unavailable", "Service indisponible"),
    (504, "Gateway Timeout", "Autre serveur trop lent"),
    (505, "HTTP Version Not Supported", "Version HTTP refusée"),
    (507, "Insufficient Storage", "Espace insuffisant"),
    (
        511,
        "Network Authentication Required",
        "Connexion au réseau nécessaire",
    ),
];

#[cfg(test)]
mod tests {
    use super::reformat;
    use crate::tests::ask;

    #[test]
    fn bases() {
        let all = ["255", "0xFF", "0b11111111", "0o377"];
        for query in ["0xff", "0b1111_1111", "base 255", "hex 0o377"] {
            assert_eq!(ask(query), all, "{query}");
        }
        assert!(ask("0xzz").is_empty());
    }

    #[test]
    fn encodings_go_both_ways() {
        assert_eq!(ask("b64 été")[0], "w6l0w6k=");
        assert_eq!(ask("b64 w6l0w6k=")[0], "été");
        assert_eq!(ask("url été 1")[0], "%C3%A9t%C3%A9%201");
        assert_eq!(ask("url a%20b%C3%A9")[0], "a bé");
        assert_eq!(ask("url 100%"), ["100%25"]);
    }

    #[test]
    fn known_hashes() {
        let found = ask("md5 abc");
        assert!(found[0].starts_with("ba7816bf8f01cfea"));
        assert_eq!(found[1], "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(found[2], "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn json_and_tokens() {
        assert_eq!(ask(r#"json {"b": 1, "a": [2]}"#)[1], r#"{"b":1,"a":[2]}"#);
        assert!(ask("json {").is_empty());
        let exact = r#"{"id":12345678901234567890123,"x":1.10,"t":"a \\\" , { b","v":[],"o":{}}"#;
        assert_eq!(reformat(exact, false).unwrap(), exact);
        let wide = reformat(exact, true).unwrap();
        assert!(wide.starts_with("{\n  \"id\": 12345678901234567890123,\n  \"x\": 1.10,"));
        assert_eq!(reformat(&wide, false).unwrap(), exact);
        let nested = |n: usize| "[".repeat(n) + "1" + &"]".repeat(n);
        assert!(reformat(&nested(128), true).is_some());
        assert!(reformat(&nested(129), true).is_none());
        let token = "jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjMifQ.x";
        assert_eq!(ask(token), [r#"{"sub":"123"}"#, r#"{"alg":"HS256"}"#]);
        assert_eq!(ask("http 404"), ["404 Not Found"]);
        assert_eq!(ask("http théière"), ["418 I'm a teapot"]);
    }
}
