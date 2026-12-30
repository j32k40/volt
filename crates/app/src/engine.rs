//! Transforme une saisie en résultats classés.

use volt_core::apps::App;
use volt_core::commands::SystemCommand;
use volt_core::config::Config;
use volt_core::fuzzy::Fuzzy;
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_core::{calc, text, units, web};

const MAX_APPS: usize = 6;
const MAX_FILES: usize = 10;
const MAX_PASSAGES: usize = 6;
/// Nombre de noms à demander à l'index : assez pour que l'usage puisse remonter un
/// fichier souvent ouvert.
pub const FILE_CANDIDATES: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(App),
    /// Fichier ou dossier, chemin en WTF-8.
    Open(Vec<u8>),
    /// Affiche dans l'Explorateur.
    Reveal(Vec<u8>),
    OpenUrl(String),
    /// Texte en WTF-8, pour copier un chemin sans perte.
    Copy(Vec<u8>),
    /// À exécuter seulement après confirmation si la commande l'exige.
    System(SystemCommand),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub tag: &'static str,
    pub action: Action,
}

impl Action {
    /// Identifiant pour le classement par usage. Rien n'est retenu des calculs
    /// ni des recherches web.
    pub fn usage_id(&self) -> Option<String> {
        match self {
            Self::Launch(app) => Some(format!("app:{}", app.id)),
            Self::System(c) => Some(c.id().to_owned()),
            Self::Open(path) => Some(file_id(path)),
            Self::OpenUrl(_) | Self::Copy(_) | Self::Reveal(_) => None,
        }
    }
}

fn file_id(path: &[u8]) -> String {
    format!("file:{}", String::from_utf8_lossy(path))
}

/// Fichier trouvé par son nom, avec le score de l'index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: Vec<u8>,
    pub score: u32,
}

/// Fichier trouvé par son contenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    pub path: Vec<u8>,
    pub excerpt: String,
}

pub struct Sources<'a> {
    pub apps: &'a [App],
    pub config: &'a Config,
    pub usage: &'a Usage,
    pub files: &'a [FileHit],
    pub passages: &'a [Passage],
    pub texts: &'static Texts,
    pub now: u64,
}

impl Sources<'_> {
    pub fn results(&self, input: &str) -> Vec<Item> {
        let query = input.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let mut items: Vec<Item> = self.answer(query).into_iter().collect();
        let shortcut = web::match_shortcut(&self.config.web_shortcuts, query).and_then(|(s, q)| {
            Some(self.web(&format!("{} : {q}", s.name), web::build_url(&s.url, q)?))
        });
        items.extend(shortcut);

        let mut ranked = self.apps_and_commands(query);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        items.extend(ranked.into_iter().take(MAX_APPS).map(|(_, item)| item));
        items.extend(self.files());
        items.extend(self.passages());

        // Toujours en dernier : la recherche web reste accessible sans gêner.
        let fallback = web::build_url(&self.config.search_engine, query);
        items.extend(
            fallback.map(|url| self.web(&format!("{} : {query}", self.texts.search_web), url)),
        );
        items
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let value = calc::eval(query).map(calc::format).or_else(|| {
            units::convert(query).map(|c| format!("{} {}", calc::format(c.value), c.unit))
        })?;
        Some(Item {
            title: value.clone(),
            subtitle: text::display_safe(query),
            tag: self.texts.tag_copy,
            action: Action::Copy(value.into_bytes()),
        })
    }

    fn files(&self) -> Vec<Item> {
        let mut ranked: Vec<_> = self
            .files
            .iter()
            // L'usage compte jusqu'à changer de catégorie de correspondance.
            .map(|f| {
                (
                    f64::from(f.score)
                        + 600.0 * self.usage.weight(&file_id(&f.path), self.now).ln_1p(),
                    f,
                )
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
        ranked
            .into_iter()
            .take(MAX_FILES)
            .map(|(_, f)| self.file(&f.path, None))
            .collect()
    }

    fn passages(&self) -> Vec<Item> {
        self.passages
            .iter()
            .take(MAX_PASSAGES)
            .map(|p| self.file(&p.path, Some(&p.excerpt)))
            .collect()
    }

    fn file(&self, path: &[u8], excerpt: Option<&str>) -> Item {
        let text = String::from_utf8_lossy(path);
        let (folder, name) = text.rsplit_once(['\\', '/']).unwrap_or(("", &text));
        Item {
            title: text::display_safe(name),
            subtitle: excerpt.map_or_else(|| text::display_safe(folder), str::to_owned),
            tag: if excerpt.is_some() {
                self.texts.tag_content
            } else {
                self.texts.tag_file
            },
            action: Action::Open(path.to_vec()),
        }
    }

    fn web(&self, title: &str, url: String) -> Item {
        Item {
            title: text::display_safe(title),
            subtitle: String::new(),
            tag: self.texts.tag_web,
            action: Action::OpenUrl(url),
        }
    }

    fn apps_and_commands(&self, query: &str) -> Vec<(f64, Item)> {
        let mut fuzzy = Fuzzy::new(query);
        let mut ranked = Vec::new();
        let mut add = |score: u32, title: &str, tag, action: Action| {
            let id = action.usage_id().unwrap_or_default();
            let item = Item {
                title: text::display_safe(title),
                subtitle: String::new(),
                tag,
                action,
            };
            ranked.push((self.usage.rank(score, &id, self.now), item));
        };
        for app in self.apps {
            if let Some(score) = fuzzy.score(&app.name) {
                add(
                    score,
                    &app.name,
                    self.texts.tag_app,
                    Action::Launch(app.clone()),
                );
            }
        }
        for command in SystemCommand::ALL {
            let best = command
                .names()
                .into_iter()
                .filter_map(|n| fuzzy.score(n).map(|s| (s, n)))
                .max_by_key(|(s, _)| *s);
            if let Some((score, name)) = best {
                add(score, name, self.texts.tag_command, Action::System(command));
            }
        }
        ranked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use volt_core::lang::Lang;

    fn run(input: &str, usage: &Usage) -> Vec<Item> {
        let app = |name: &str| App {
            name: name.into(),
            id: format!("id.{name}"),
        };
        Sources {
            apps: &[
                app("Bloc-notes"),
                app("Firefox"),
                app("Fichiers"),
                app("Word"),
            ],
            config: &Config::default(),
            usage,
            files: &[
                FileHit {
                    path: br"C:\a\finances.xlsx".to_vec(),
                    score: 3900,
                },
                FileHit {
                    path: br"C:\b\fiche.txt".to_vec(),
                    score: 3800,
                },
            ],
            passages: &[Passage {
                path: br"C:\c\note.md".to_vec(),
                excerpt: "…fin de mois…".into(),
            }],
            texts: Lang::Fr.texts(),
            now: 1_000,
        }
        .results(input)
    }

    #[test]
    fn app_first_then_web_fallback() {
        let items = run("frfx", &Usage::default());
        assert_eq!(items[0].title, "Firefox");
        assert_eq!(
            items.last().unwrap().action,
            Action::OpenUrl("https://duckduckgo.com/?q=frfx".into())
        );
        assert!(run("  ", &Usage::default()).is_empty());
    }

    #[test]
    fn usage_breaks_ties() {
        let mut usage = Usage::default();
        // À score égal, l'ordre est alphabétique.
        assert_eq!(run("fi", &usage)[0].title, "Fichiers");
        for _ in 0..5 {
            usage.record("app:id.Firefox", 1_000);
        }
        assert_eq!(run("fi", &usage)[0].title, "Firefox");
    }

    #[test]
    fn answers_and_shortcuts_come_first() {
        let u = Usage::default();
        assert_eq!(
            run("200 + 10%", &u)[0].action,
            Action::Copy(b"220".to_vec())
        );
        assert_eq!(run("10 km en m", &u)[0].title, "10000 m");
        assert_eq!(
            run("yt chat", &u)[0].action,
            Action::OpenUrl("https://www.youtube.com/results?search_query=chat".into())
        );
    }

    #[test]
    fn files_then_passages_and_usage_reorders_files() {
        let titles =
            |u: &Usage| -> Vec<String> { run("fi", u).into_iter().map(|i| i.title).collect() };
        let mut usage = Usage::default();
        let all = titles(&usage);
        assert_eq!(all[2..5], ["finances.xlsx", "fiche.txt", "note.md"]);
        usage.record(r"file:C:\b\fiche.txt", 1_000);
        assert_eq!(titles(&usage)[2..4], ["fiche.txt", "finances.xlsx"]);
        let items = run("fi", &usage);
        assert_eq!(
            (items[2].subtitle.as_str(), items[4].subtitle.as_str()),
            (r"C:\b", "…fin de mois…")
        );
    }

    #[test]
    fn commands_match_both_languages() {
        for q in ["redemarrer", "restart"] {
            assert_eq!(
                run(q, &Usage::default())[0].action,
                Action::System(SystemCommand::Restart)
            );
        }
    }
}
