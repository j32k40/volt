//! Recherche web : moteur par défaut et raccourcis du type « yt chat ».

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebShortcut {
    pub keyword: String,
    pub name: String,
    /// Adresse contenant `{q}`, remplacé par la requête encodée.
    pub url: String,
}

impl WebShortcut {
    pub fn new(keyword: &str, name: &str, url: &str) -> Self {
        Self {
            keyword: keyword.into(),
            name: name.into(),
            url: url.into(),
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.keyword.is_empty()
            && !self.keyword.contains(char::is_whitespace)
            && is_valid_template(&self.url)
    }
}

/// N'accepte que `http(s)://hôte/...{q}` : la requête ne peut pas changer d'hôte.
pub fn is_valid_template(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        && rest[host.len()..].contains("{q}")
        && url.chars().all(|c| c.is_ascii_graphic())
}

pub fn encode(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    for b in query.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Adresse à ouvrir, ou `None` si le modèle est invalide ou la requête vide.
pub fn build_url(template: &str, query: &str) -> Option<String> {
    let query = query.trim();
    (!query.is_empty() && is_valid_template(template))
        .then(|| template.replace("{q}", &encode(query)))
}

/// Reconnaît « mot-clé requête » et renvoie le raccourci et la requête.
pub fn match_shortcut<'a, 'q>(
    shortcuts: &'a [WebShortcut],
    input: &'q str,
) -> Option<(&'a WebShortcut, &'q str)> {
    let (key, query) = input.trim_start().split_once(char::is_whitespace)?;
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    shortcuts
        .iter()
        .find(|s| s.is_valid() && s.keyword.to_lowercase() == key.to_lowercase())
        .map(|s| (s, query))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yt() -> Vec<WebShortcut> {
        vec![WebShortcut::new(
            "yt",
            "YouTube",
            "https://www.youtube.com/results?search_query={q}",
        )]
    }

    #[test]
    fn shortcut_builds_encoded_url() {
        let list = yt();
        let (s, q) = match_shortcut(&list, "YT  chat & café").unwrap();
        assert_eq!(
            build_url(&s.url, q).unwrap(),
            "https://www.youtube.com/results?search_query=chat%20%26%20caf%C3%A9"
        );
        assert!(match_shortcut(&list, "yt").is_none());
        assert!(match_shortcut(&list, "yt  ").is_none());
        assert!(match_shortcut(&list, "ytchat x").is_none());
    }

    #[test]
    fn dangerous_templates_are_refused() {
        for bad in [
            "file:///c:/{q}",
            "javascript:{q}",
            "https://{q}",
            "https://{q}.example.com/",
            "https:///{q}",
            "https://user@example.com/{q}",
            "https://example.com/",
            "https://example.com/ {q}",
        ] {
            assert!(!is_valid_template(bad), "{bad}");
        }
        assert!(is_valid_template("https://example.com/?q={q}"));
        // Trouvé par fuzzing : ici, tout ce qui suit « # » n'est plus le site.
        assert_eq!(
            build_url("https://example.com#@{q}", "a/@b.fr").as_deref(),
            Some("https://example.com#@a%2F%40b.fr")
        );
    }
}
