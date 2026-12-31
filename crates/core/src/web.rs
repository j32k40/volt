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

/// Raccourcis toujours disponibles. Ceux des réglages passent avant.
const BUILT_IN: &[[&str; 3]] = &[
    ["g", "Google", "https://www.google.com/search?q={q}"],
    ["ddg", "DuckDuckGo", "https://duckduckgo.com/?q={q}"],
    ["bing", "Bing", "https://www.bing.com/search?q={q}"],
    ["qwant", "Qwant", "https://www.qwant.com/?q={q}"],
    ["ecosia", "Ecosia", "https://www.ecosia.org/search?q={q}"],
    [
        "brave",
        "Brave Search",
        "https://search.brave.com/search?q={q}",
    ],
    [
        "img",
        "Google Images",
        "https://www.google.com/search?tbm=isch&q={q}",
    ],
    [
        "gmaps",
        "Google Maps",
        "https://www.google.com/maps/search/{q}",
    ],
    [
        "news",
        "Google News",
        "https://news.google.com/search?q={q}",
    ],
    [
        "tr",
        "Google Traduction",
        "https://translate.google.com/?op=translate&text={q}",
    ],
    [
        "deepl",
        "DeepL",
        "https://www.deepl.com/translator#auto/fr/{q}",
    ],
    [
        "wr",
        "WordReference",
        "https://www.wordreference.com/enfr/{q}",
    ],
    [
        "def",
        "Larousse",
        "https://www.larousse.fr/dictionnaires/francais/{q}",
    ],
    [
        "wikt",
        "Wiktionnaire",
        "https://fr.wiktionary.org/w/index.php?search={q}",
    ],
    [
        "wen",
        "Wikipedia (EN)",
        "https://en.wikipedia.org/w/index.php?search={q}",
    ],
    [
        "wa",
        "WolframAlpha",
        "https://www.wolframalpha.com/input?i={q}",
    ],
    ["chatgpt", "ChatGPT", "https://chatgpt.com/?q={q}"],
    ["claude", "Claude", "https://claude.ai/new?q={q}"],
    [
        "perplexity",
        "Perplexity",
        "https://www.perplexity.ai/search?q={q}",
    ],
    ["reddit", "Reddit", "https://www.reddit.com/search/?q={q}"],
    ["twitter", "X", "https://x.com/search?q={q}"],
    ["bsky", "Bluesky", "https://bsky.app/search?q={q}"],
    [
        "insta",
        "Instagram",
        "https://www.instagram.com/explore/search/keyword/?q={q}",
    ],
    ["tiktok", "TikTok", "https://www.tiktok.com/search?q={q}"],
    [
        "pin",
        "Pinterest",
        "https://www.pinterest.com/search/pins/?q={q}",
    ],
    ["twitch", "Twitch", "https://www.twitch.tv/search?term={q}"],
    ["spotify", "Spotify", "https://open.spotify.com/search/{q}"],
    ["deezer", "Deezer", "https://www.deezer.com/search/{q}"],
    ["sc", "SoundCloud", "https://soundcloud.com/search?q={q}"],
    ["imdb", "IMDb", "https://www.imdb.com/find/?q={q}"],
    [
        "allocine",
        "AlloCiné",
        "https://www.allocine.fr/rechercher/?q={q}",
    ],
    [
        "steam",
        "Steam",
        "https://store.steampowered.com/search/?term={q}",
    ],
    ["amazon", "Amazon", "https://www.amazon.fr/s?k={q}"],
    ["ebay", "eBay", "https://www.ebay.fr/sch/i.html?_nkw={q}"],
    [
        "lbc",
        "Leboncoin",
        "https://www.leboncoin.fr/recherche?text={q}",
    ],
    [
        "fnac",
        "Fnac",
        "https://www.fnac.com/SearchResult/ResultList.aspx?Search={q}",
    ],
    [
        "gmail",
        "Gmail",
        "https://mail.google.com/mail/u/0/#search/{q}",
    ],
    [
        "drive",
        "Google Drive",
        "https://drive.google.com/drive/search?q={q}",
    ],
    [
        "so",
        "Stack Overflow",
        "https://stackoverflow.com/search?q={q}",
    ],
    [
        "mdn",
        "MDN",
        "https://developer.mozilla.org/fr/search?q={q}",
    ],
    ["npm", "npm", "https://www.npmjs.com/search?q={q}"],
    ["pypi", "PyPI", "https://pypi.org/search/?q={q}"],
    ["crates", "crates.io", "https://crates.io/search?q={q}"],
    ["nuget", "NuGet", "https://www.nuget.org/packages?q={q}"],
    [
        "docker",
        "Docker Hub",
        "https://hub.docker.com/search?q={q}",
    ],
    ["devdocs", "DevDocs", "https://devdocs.io/#q={q}"],
    [
        "learn",
        "Microsoft Learn",
        "https://learn.microsoft.com/fr-fr/search/?terms={q}",
    ],
    [
        "hf",
        "Hugging Face",
        "https://huggingface.co/models?search={q}",
    ],
    [
        "arxiv",
        "arXiv",
        "https://arxiv.org/search/?searchtype=all&query={q}",
    ],
    [
        "pubmed",
        "PubMed",
        "https://pubmed.ncbi.nlm.nih.gov/?term={q}",
    ],
    [
        "scholar",
        "Google Scholar",
        "https://scholar.google.com/scholar?q={q}",
    ],
];

/// Raccourci toujours disponible appelé par cette saisie, avec sa requête.
pub fn match_built_in(input: &str) -> Option<(&'static str, String)> {
    let (key, query) = input.trim_start().split_once(char::is_whitespace)?;
    let [_, name, url] = BUILT_IN.iter().find(|s| s[0].eq_ignore_ascii_case(key))?;
    Some((name, build_url(url, query)?))
}

/// Mots-clés et noms, pour l'aide.
pub fn built_in() -> impl Iterator<Item = (&'static str, &'static str)> {
    BUILT_IN.iter().map(|[key, name, _]| (*key, *name))
}

/// Fins d'adresse reconnues sans « https:// ». Celles qui sont aussi des extensions de
/// fichier, comme « .md » ou « .rs », n'y sont pas.
const ENDINGS: &[&str] = &[
    "app", "be", "blog", "ca", "ch", "cloud", "com", "de", "dev", "edu", "es", "eu", "fr", "gg",
    "gouv", "gov", "info", "io", "it", "lu", "me", "net", "nl", "online", "org", "shop", "site",
    "store", "tech", "tv", "uk", "us", "xyz",
];

/// Adresse web tapée telle quelle, comme « example.com/page ».
pub fn as_address(input: &str) -> Option<String> {
    let input = input.trim();
    if input.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let known = ["https://", "http://"].iter().find(|p| {
        input
            .get(..p.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(p))
    });
    let rest = known.map_or(input, |p| &input[p.len()..]);
    let host = rest.split(['/', '?', '#']).next()?;
    let name = host.split(':').next()?;
    let labels: Vec<&str> = name.split('.').collect();
    let plain = |l: &&str| {
        !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-') && !l.starts_with('-')
    };
    if !labels.iter().all(plain) || host.contains('@') {
        return None;
    }
    let ending = labels.last()?.to_lowercase();
    match known {
        Some(_) => Some(input.to_owned()),
        None if labels.len() > 1 && ENDINGS.contains(&ending.as_str()) => {
            Some(format!("https://{input}"))
        }
        None => None,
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
    fn built_in_shortcuts_are_valid_and_unique() {
        for (n, [key, name, url]) in BUILT_IN.iter().enumerate() {
            assert!(WebShortcut::new(key, name, url).is_valid(), "{key}");
            assert!(BUILT_IN[..n].iter().all(|s| s[0] != *key), "{key}");
        }
        let (name, url) = match_built_in("SO async rust").unwrap();
        assert_eq!(name, "Stack Overflow");
        assert_eq!(url, "https://stackoverflow.com/search?q=async%20rust");
        assert!(match_built_in("so").is_none());
    }

    #[test]
    fn addresses_are_not_files() {
        for (typed, opened) in [
            ("example.com", "https://example.com"),
            ("sub.example.co.uk/a?b=c", "https://sub.example.co.uk/a?b=c"),
            ("HTTP://localhost:3000", "HTTP://localhost:3000"),
        ] {
            assert_eq!(as_address(typed).as_deref(), Some(opened));
        }
        for not in [
            "notes.md",
            "main.rs",
            "3.14",
            "a.b",
            "example.com bonjour",
            ".com",
            "moi@example.com",
            "https://",
            "https://moi@example.com/",
            "file:///c:/x.com",
            "",
        ] {
            assert!(as_address(not).is_none(), "{not}");
        }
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
