//! Favoris des navigateurs, jeux Steam et ordinateurs connus de SSH, d'après leurs fichiers.

use serde_json::Value;

const MAX_DEPTH: usize = 40;
/// Une sauvegarde de Firefox décompressée ne dépasse pas cette taille.
const MAX_JSON: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub name: String,
    pub url: String,
}

/// Fichier « Bookmarks » de Chrome, Edge, Brave, Vivaldi ou Opera.
pub fn chromium(file: &[u8]) -> Vec<Bookmark> {
    let mut out = Vec::new();
    if let Ok(root) = serde_json::from_slice::<Value>(file)
        && let Some(roots) = root["roots"].as_object()
    {
        for folder in roots.values() {
            walk(folder, "name", "url", 0, &mut out);
        }
    }
    out
}

/// Sauvegarde quotidienne de Firefox (« .jsonlz4 »).
pub fn firefox(file: &[u8]) -> Vec<Bookmark> {
    let mut out = Vec::new();
    let size = |b: &[u8; 4]| u32::from_le_bytes(*b) as usize;
    if let Some((len, body)) = file
        .strip_prefix(b"mozLz40\0")
        .and_then(|rest| rest.split_first_chunk::<4>())
        && size(len) <= MAX_JSON
        && let Ok(json) = lz4_flex::block::decompress(body, size(len))
        && let Ok(root) = serde_json::from_slice::<Value>(&json)
    {
        walk(&root, "title", "uri", 0, &mut out);
    }
    out
}

fn walk(node: &Value, name: &str, url: &str, depth: usize, out: &mut Vec<Bookmark>) {
    if depth > MAX_DEPTH {
        return;
    }
    if let (Some(title), Some(link)) = (node[name].as_str(), node[url].as_str())
        && (link.starts_with("https://") || link.starts_with("http://"))
    {
        out.push(Bookmark {
            name: if title.trim().is_empty() { link } else { title }.into(),
            url: link.into(),
        });
    }
    for child in node["children"].as_array().into_iter().flatten() {
        walk(child, name, url, depth + 1, out);
    }
}

/// Valeurs de cette clé dans un fichier de Steam (« .vdf » ou « .acf »).
pub fn steam_values(text: &str, key: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.trim().split('"');
            let (_, found, _, value) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            found
                .eq_ignore_ascii_case(key)
                .then(|| value.replace("\\\\", "\\"))
        })
        .collect()
}

/// Noms d'ordinateurs du fichier « ~/.ssh/config », sans les modèles comme « *.exemple ».
pub fn ssh_hosts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter_map(|line| line.trim().split_once(char::is_whitespace))
        .filter(|(key, _)| key.eq_ignore_ascii_case("host"))
        .flat_map(|(_, names)| names.split_whitespace())
        .filter(|name| is_host(name))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Rien qui puisse passer pour une option ou une autre commande.
pub fn is_host(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@');
    !name.is_empty() && !name.starts_with('-') && name.chars().all(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_browsers() {
        let chrome = br#"{"roots":{"bar":{"children":[
            {"name":"Recettes","type":"url","url":"https://example.com/r"},
            {"name":"Piege","type":"url","url":"javascript:alert(1)"},
            {"name":"Dossier","children":[{"name":"","url":"http://example.org/"}]}]}}}"#;
        let found = chromium(chrome);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "Recettes");
        assert_eq!(found[1].name, "http://example.org/");

        let json = br#"{"title":"","children":[{"title":"Volt","uri":"https://example.com/"}]}"#;
        let mut file = b"mozLz40\0".to_vec();
        file.extend((json.len() as u32).to_le_bytes());
        file.extend(lz4_flex::block::compress(json));
        assert_eq!(firefox(&file)[0].name, "Volt");
        for len in 0..file.len() {
            firefox(&file[..len]);
        }
        assert!(chromium(b"{").is_empty());
    }

    #[test]
    fn reads_steam_and_ssh_files() {
        let text = "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\"\n}";
        assert_eq!(steam_values(text, "name"), ["Portal 2"]);
        assert_eq!(
            steam_values("\"path\" \"D:\\\\Jeux\"", "path"),
            [r"D:\Jeux"]
        );
        let config = "Host maison bureau\n  HostName 10.0.0.1\nHost *.exemple -oProxy a;b\n";
        assert_eq!(ssh_hosts(config), ["bureau", "maison"]);
    }
}
