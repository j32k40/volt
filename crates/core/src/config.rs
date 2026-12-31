//! Réglages, enregistrés en TOML. Une valeur invalide revient à son défaut.

use crate::hotkey::Hotkey;
use crate::lang::Lang;
use crate::snippets::TextShortcut;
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
    pub search_engine: String,
    pub content_folders: Vec<String>,
    pub web_shortcuts: Vec<WebShortcut>,
    pub text_shortcuts: Vec<TextShortcut>,
    /// Lire aussi le texte des images, dans les dossiers de contenu.
    pub read_images: bool,
    /// Désactivé au départ : à l'utilisateur de décider si ses copies sont retenues.
    pub clipboard_history: bool,
    /// Préparer les documents pour la recherche par le sens.
    pub meaning: bool,
    /// Extensions refusées, par leur identifiant.
    pub disabled_tools: Vec<String>,
    /// Laisser le raccourci aux jeux et aux applis en plein écran.
    pub quiet_in_full_screen: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: Hotkey::default().to_string(),
            theme: Theme::System,
            language: Language::System,
            start_with_windows: false,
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
            text_shortcuts: Vec::new(),
            read_images: true,
            clipboard_history: false,
            meaning: false,
            disabled_tools: Vec::new(),
            quiet_in_full_screen: false,
        }
    }
}

impl Config {
    /// Réglages du premier lancement.
    pub fn first(lang: Lang) -> Self {
        let mut c = Self::default();
        if lang == Lang::En {
            for s in &mut c.web_shortcuts {
                s.url = s.url.replace("//fr.wikipedia.org", "//en.wikipedia.org");
            }
        }
        c
    }

    /// Une valeur inconnue revient à son défaut sans toucher aux autres. Le booléen dit si
    /// quelque chose a été écarté. Erreur si le texte n'est pas du TOML valide.
    pub fn from_toml(text: &str) -> Result<(Self, bool), toml::de::Error> {
        let mut table: toml::Table = toml::from_str(text)?;
        let before = table.len();
        table.retain(|key, value| {
            let alone = toml::Table::from_iter([(key.to_string(), value.clone())]);
            alone.try_into::<Self>().is_ok()
        });
        let mut dropped = table.len() < before;
        let mut c: Self = table.try_into()?;
        let hotkey = Hotkey::parse(&c.hotkey);
        dropped |= hotkey.is_none();
        c.hotkey = hotkey.unwrap_or_default().to_string();
        if !is_valid_template(&c.search_engine) {
            c.search_engine = DEFAULT_ENGINE.into();
            dropped = true;
        }
        // Les identifiants sont en minuscules ; le fichier a pu être écrit à la main.
        for id in &mut c.disabled_tools {
            *id = id.trim().to_lowercase();
        }
        let shortcuts = c.web_shortcuts.len();
        c.web_shortcuts.retain(WebShortcut::is_valid);
        dropped |= c.web_shortcuts.len() < shortcuts;
        let shortcuts = c.text_shortcuts.len();
        c.text_shortcuts.retain(TextShortcut::is_valid);
        dropped |= c.text_shortcuts.len() < shortcuts;
        Ok((c, dropped))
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
            clipboard_history: true,
            read_images: false,
            text_shortcuts: vec![TextShortcut::from_line(r"cdt, Cordialement,\nZoé").unwrap()],
            ..Config::default()
        };
        assert_eq!(
            Config::from_toml(&c.to_toml().unwrap()).unwrap(),
            (c, false)
        );
    }

    #[test]
    fn missing_or_bad_values_fall_back() {
        assert_eq!(Config::from_toml("").unwrap(), (Config::default(), false));
        let (c, dropped) = Config::from_toml(
            "hotkey = 'K'\nsearch_engine = 'file:///{q}'\n[[web_shortcuts]]\nkeyword = 'x'\nname = 'X'\nurl = 'javascript:{q}'",
        )
        .unwrap();
        assert!(dropped);
        assert_eq!(c.hotkey, "Alt+Space");
        assert_eq!(c.search_engine, DEFAULT_ENGINE);
        assert!(c.web_shortcuts.is_empty());
        assert!(Config::from_toml("hotkey = [").is_err());
    }

    #[test]
    fn one_unknown_value_does_not_lose_the_others() {
        let text = "theme = 'blue'\nhotkey = 'Ctrl+K'\ncontent_folders = ['D:\\Notes']";
        let (c, dropped) = Config::from_toml(text).unwrap();
        assert!(dropped);
        assert_eq!((c.theme, c.hotkey.as_str()), (Theme::System, "Ctrl+K"));
        assert_eq!(c.content_folders, [r"D:\Notes"]);
    }

    #[test]
    fn wikipedia_follows_the_first_language() {
        let url = |lang| Config::first(lang).web_shortcuts[1].url.clone();
        assert!(url(Lang::En).contains("//en.wikipedia"));
        assert!(url(Lang::Fr).contains("//fr.wikipedia"));
    }
}
