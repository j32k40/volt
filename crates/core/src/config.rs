//! Réglages, enregistrés en TOML. Une valeur invalide revient à son défaut.

use crate::hotkey::Hotkey;
use crate::web::{WebShortcut, is_valid_template};
use serde::{Deserialize, Serialize};

pub const DEFAULT_ENGINE: &str = "https://duckduckgo.com/?q={q}";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Fr,
    En,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    pub theme: Theme,
    pub language: Language,
    pub start_with_windows: bool,
    pub fast_ntfs: bool,
    pub search_engine: String,
    pub content_folders: Vec<String>,
    pub web_shortcuts: Vec<WebShortcut>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: Hotkey::default().to_string(),
            theme: Theme::System,
            language: Language::System,
            start_with_windows: false,
            fast_ntfs: false,
            search_engine: DEFAULT_ENGINE.into(),
            content_folders: Vec::new(),
            web_shortcuts: vec![
                WebShortcut::new(
                    "yt",
                    "YouTube",
                    "https://www.youtube.com/results?search_query={q}",
                ),
                WebShortcut::new(
                    "w",
                    "Wikipedia",
                    "https://fr.wikipedia.org/w/index.php?search={q}",
                ),
                WebShortcut::new("gh", "GitHub", "https://github.com/search?q={q}"),
                WebShortcut::new(
                    "maps",
                    "OpenStreetMap",
                    "https://www.openstreetmap.org/search?query={q}",
                ),
            ],
        }
    }
}

impl Config {
    /// Erreur si le texte n'est pas du TOML valide : l'appelant garde alors
    /// l'ancien fichier de côté avant d'écrire les valeurs par défaut.
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        let mut c: Self = toml::from_str(text)?;
        c.hotkey = Hotkey::parse(&c.hotkey).unwrap_or_default().to_string();
        if !is_valid_template(&c.search_engine) {
            c.search_engine = DEFAULT_ENGINE.into();
        }
        c.web_shortcuts.retain(WebShortcut::is_valid);
        Ok(c)
    }

    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_windows_paths() {
        let c = Config {
            content_folders: vec![r"C:\Users\Zoé\Mes notes".into()],
            theme: Theme::Dark,
            ..Config::default()
        };
        assert_eq!(Config::from_toml(&c.to_toml().unwrap()).unwrap(), c);
    }

    #[test]
    fn missing_or_bad_values_fall_back() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
        let c = Config::from_toml(
            "hotkey = 'K'\nsearch_engine = 'file:///{q}'\n[[web_shortcuts]]\nkeyword = 'x'\nname = 'X'\nurl = 'javascript:{q}'",
        )
        .unwrap();
        assert_eq!(c.hotkey, "Alt+Space");
        assert_eq!(c.search_engine, DEFAULT_ENGINE);
        assert!(c.web_shortcuts.is_empty());
        assert!(Config::from_toml("hotkey = [").is_err());
    }
}
