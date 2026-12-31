//! Transforme une saisie en résultats classés.

use volt_core::apps::App;
use volt_core::commands::SystemCommand;
use volt_core::config::Config;
use volt_core::fuzzy::Fuzzy;
use volt_core::history::{Entry, History};
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_core::{calc, text, units, web};

const MAX_APPS: usize = 6;
const MAX_FILES: usize = 10;
/// Au-delà, la barre couperait la fin du nom, donc son extension.
const MAX_TITLE: usize = 60;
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
    /// Colle ce texte dans l'appli précédente.
    Paste(String),
    /// À exécuter seulement après confirmation si la commande l'exige.
    System(SystemCommand),
    /// Copie le texte de l'image qui est dans le presse-papiers.
    ReadImage,
    /// Montre l'historique du presse-papiers.
    Browse,
    /// Vide l'historique, après confirmation.
    ClearHistory,
    Settings,
    /// Simple message : rien à faire.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub tag: &'static str,
    pub action: Action,
    pub icon: Option<IconKey>,
    /// Rappel des touches utiles pour cette ligne, vide s'il n'y en a pas.
    pub hints: &'static str,
}

/// Icône d'un résultat. Les fichiers d'un même type partagent la même.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconKey {
    App(App),
    Program(Vec<u8>),
    /// Extension en minuscules, vide si le nom n'en a pas.
    Type(String),
    Folder,
}

impl IconKey {
    fn of_file(name: &str) -> Self {
        // Une extension connue de Windows est courte, et sans espace.
        let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
        let known = |e: &String| e.len() <= 16 && e.chars().all(char::is_alphanumeric);
        Self::Type(extension.filter(known).unwrap_or_default())
    }
}

impl Action {
    /// Identifiant pour le classement par usage. Rien n'est retenu des calculs
    /// ni des recherches web.
    pub fn usage_id(&self) -> Option<String> {
        match self {
            Self::Launch(app) => Some(format!("app:{}", app.id)),
            Self::System(c) => Some(c.id().to_owned()),
            Self::Open(path) => Some(file_id(path)),
            Self::OpenUrl(_)
            | Self::Copy(_)
            | Self::Reveal(_)
            | Self::Paste(_)
            | Self::ReadImage
            | Self::Browse
            | Self::ClearHistory
            | Self::Settings
            | Self::Nothing => None,
        }
    }

    pub fn needs_confirmation(&self) -> bool {
        match self {
            Self::System(command) => command.needs_confirmation(),
            Self::ClearHistory => true,
            _ => false,
        }
    }
}

/// Vrai si un mot de `name` commence par `query`.
fn has_word(name: &str, query: &str) -> bool {
    let (name, query) = (text::fold(name), text::fold(query));
    name.match_indices(&query)
        .any(|(at, _)| !name[..at].ends_with(char::is_alphanumeric))
}

fn file_id(path: &[u8]) -> String {
    format!("file:{}", String::from_utf8_lossy(path))
}

/// Fichier trouvé par son nom, avec le score de l'index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: Vec<u8>,
    pub dir: bool,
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
    /// Absent s'il est désactivé.
    pub history: Option<&'a History>,
    pub texts: &'static Texts,
    pub now: u64,
}

/// Mots qui ouvrent l'historique, seuls ou suivis d'une recherche.
const BROWSE: &[&str] = &["pp", "cb", "presse-papiers", "clipboard"];
/// Ce que Volt écrit dans la barre pour l'ouvrir.
pub const BROWSE_QUERY: &str = "pp ";
/// Une liste plus longue serait plus vite parcourue en tapant un mot.
const MAX_HISTORY: usize = 50;
const MAX_CLIP: usize = 90;

/// Recherche dans l'historique demandée par cette saisie.
fn browsing(query: &str) -> Option<&str> {
    let (first, rest) = query.split_once(char::is_whitespace).unwrap_or((query, ""));
    let first = text::fold(first);
    BROWSE.contains(&first.as_str()).then_some(rest)
}

impl Sources<'_> {
    pub fn results(&self, input: &str) -> Vec<Item> {
        let query = input.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let mut items = Vec::new();
        if let Some(filter) = browsing(query) {
            if let Some(history) = self.history {
                return self.clipboard(history, filter);
            }
            // Désactivé, l'historique ne doit pas cacher les autres résultats.
            let t = self.texts;
            items.push(self.message(t.clipboard, t.clipboard_off, t.settings, Action::Settings));
        }
        items.extend(self.answer(query));
        items.extend(self.text_shortcut(query));
        let shortcut = web::match_shortcut(&self.config.web_shortcuts, query).and_then(|(s, q)| {
            Some(self.web(&format!("{} : {q}", s.name), web::build_url(&s.url, q)?))
        });
        items.extend(shortcut);

        let mut ranked = self.apps_and_commands(query);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        let files = self.files();
        // Une faute de frappe n'est cherchée que si rien ne correspond : elle rapproche aussi
        // des mots sans rapport, comme « paie » et « Paint ». Elle passe donc après les
        // fichiers si l'un d'eux contient bien ce mot.
        let mut typos = Vec::new();
        if ranked.is_empty() {
            let fuzzy = Fuzzy::new(query);
            typos = self.named_like(|name| fuzzy.is_typo_of(name).then_some(1));
            if !files.iter().any(|f| has_word(&f.title, query)) {
                ranked.append(&mut typos);
            }
        }
        let items_of = |found: Vec<(f64, Item)>| found.into_iter().take(MAX_APPS).map(|(_, i)| i);
        items.extend(items_of(ranked));
        items.extend(files);
        items.extend(items_of(typos));
        items.extend(self.passages());

        // Toujours en dernier : la recherche web reste accessible sans gêner.
        let fallback = web::build_url(&self.config.search_engine, query);
        items.extend(
            fallback.map(|url| self.web(&format!("{} : {query}", self.texts.search_web), url)),
        );
        items
    }

    fn message(&self, title: &str, subtitle: &str, tag: &'static str, action: Action) -> Item {
        Item {
            title: title.into(),
            subtitle: subtitle.into(),
            tag,
            action,
            icon: None,
            hints: "",
        }
    }

    fn clipboard(&self, history: &History, filter: &str) -> Vec<Item> {
        let t = self.texts;
        let found = history.search(filter).take(MAX_HISTORY);
        let mut items: Vec<Item> = found.map(|entry| self.clip(entry)).collect();
        if history.is_empty() {
            items.push(self.message(t.clipboard, t.clipboard_empty, "", Action::Nothing));
        } else if items.is_empty() {
            items.push(self.message(t.clipboard, t.clipboard_none, "", Action::Nothing));
        } else if filter.trim().is_empty() {
            let clear = Action::ClearHistory;
            items.push(self.message(t.clipboard_clear, "", t.tag_command, clear));
        }
        items
    }

    fn clip(&self, entry: &Entry) -> Item {
        let t = self.texts;
        let age = self.now.saturating_sub(entry.at) / 60;
        let age = match age {
            0 => t.just_now.to_owned(),
            1..60 => format!("{age} {}", t.minutes),
            60..1440 => format!("{} {}", age / 60, t.hours),
            _ => format!("{} {}", age / 1440, t.days),
        };
        Item {
            title: one_line(&entry.text),
            subtitle: age,
            tag: t.tag_paste,
            action: Action::Paste(entry.text.clone()),
            icon: None,
            hints: t.hints_clip,
        }
    }

    /// Une abréviation tapée dans la barre propose aussi son texte.
    fn text_shortcut(&self, query: &str) -> Option<Item> {
        let shortcuts = &self.config.text_shortcuts;
        let found = shortcuts.iter().find(|s| s.keyword == query)?;
        Some(Item {
            title: one_line(&found.text),
            subtitle: text::display_safe(&found.keyword),
            tag: self.texts.tag_paste,
            action: Action::Paste(found.text.clone()),
            icon: None,
            hints: self.texts.hints_text,
        })
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let value = calc::eval(query, self.texts.lang)
            .map(calc::format)
            .or_else(|| {
                units::convert(query, self.texts.lang)
                    .map(|c| format!("{} {}", calc::format(c.value), c.unit))
            })?;
        Some(Item {
            title: value.clone(),
            subtitle: text::display_safe(query),
            tag: self.texts.tag_copy,
            action: Action::Copy(value.into_bytes()),
            icon: None,
            hints: "",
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
            .map(|(_, f)| self.file(&f.path, f.dir, None))
            .collect()
    }

    fn passages(&self) -> Vec<Item> {
        self.passages
            .iter()
            .take(MAX_PASSAGES)
            .map(|p| self.file(&p.path, false, Some(&p.excerpt)))
            .collect()
    }

    fn file(&self, path: &[u8], dir: bool, excerpt: Option<&str>) -> Item {
        let text = String::from_utf8_lossy(path);
        let (folder, name) = text.rsplit_once(['\\', '/']).unwrap_or(("", &text));
        let icon = match IconKey::of_file(name) {
            _ if dir => IconKey::Folder,
            IconKey::Type(e) if e == "exe" => IconKey::Program(path.to_vec()),
            other => other,
        };
        Item {
            title: text::shorten(&text::display_safe(name), MAX_TITLE),
            subtitle: excerpt.map_or_else(|| text::display_safe(folder), str::to_owned),
            tag: if excerpt.is_some() {
                self.texts.tag_content
            } else if !dir && runs(name) {
                self.texts.tag_program
            } else {
                self.texts.tag_file
            },
            action: Action::Open(path.to_vec()),
            icon: Some(icon),
            hints: self.texts.hints,
        }
    }

    fn web(&self, title: &str, url: String) -> Item {
        Item {
            title: text::display_safe(title),
            subtitle: String::new(),
            tag: self.texts.tag_web,
            action: Action::OpenUrl(url),
            icon: None,
            hints: "",
        }
    }

    fn apps_and_commands(&self, query: &str) -> Vec<(f64, Item)> {
        let mut fuzzy = Fuzzy::new(query);
        let mut found = self.named_like(|name| fuzzy.score(name));
        for command in SystemCommand::ALL {
            let known = |i: &(f64, Item)| i.1.action == Action::System(command);
            if let Some(name) = command.synonyms().iter().find(|n| fuzzy.begins(n))
                && !found.iter().any(known)
            {
                found.push(self.command(1, name, command));
            }
        }
        let texts = self.texts;
        let others: [(&[&str], _, _); 2] = [
            (
                &["Presse-papiers", "Clipboard"],
                texts.clipboard,
                Action::Browse,
            ),
            (
                &["OCR", texts.read_image],
                texts.read_image,
                Action::ReadImage,
            ),
        ];
        for (names, title, action) in others {
            if let Some(name) = names.iter().find(|name| fuzzy.begins(name)) {
                // « texte » seul cherche plutôt une appli ou un fichier.
                let score = match action {
                    Action::ReadImage if *name != "OCR" && !query.contains(' ') => continue,
                    _ => fuzzy.score(name).unwrap_or(1),
                };
                found.push(self.named(score, title, texts.tag_command, action, None));
            }
        }
        found
    }

    fn named_like(&self, mut score: impl FnMut(&str) -> Option<u32>) -> Vec<(f64, Item)> {
        let mut ranked = Vec::new();
        for app in self.apps {
            if let Some(score) = score(&app.name) {
                let action = Action::Launch(app.clone());
                let icon = Some(IconKey::App(app.clone()));
                ranked.push(self.named(score, &app.name, self.texts.tag_app, action, icon));
            }
        }
        for command in SystemCommand::ALL {
            let best = command
                .names()
                .into_iter()
                .filter_map(|n| score(n).map(|s| (s, n)))
                .max_by_key(|(s, _)| *s);
            ranked.extend(best.map(|(score, name)| self.command(score, name, command)));
        }
        ranked
    }

    fn command(&self, score: u32, name: &str, command: SystemCommand) -> (f64, Item) {
        let action = Action::System(command);
        self.named(score, name, self.texts.tag_command, action, None)
    }

    fn named(
        &self,
        score: u32,
        title: &str,
        tag: &'static str,
        action: Action,
        icon: Option<IconKey>,
    ) -> (f64, Item) {
        let id = action.usage_id().unwrap_or_default();
        let item = Item {
            title: text::display_safe(title),
            subtitle: String::new(),
            tag,
            action,
            icon,
            hints: "",
        };
        (self.usage.rank(score, &id, self.now), item)
    }
}

/// Début d'un texte, sur une ligne.
fn one_line(text: &str) -> String {
    // De quoi remplir la ligne, sans relire un long texte entier.
    let start: String = text.trim_start().chars().take(4 * MAX_CLIP).collect();
    let words: Vec<&str> = start.split_whitespace().collect();
    let mut out = text::display_safe(&words.join(" "));
    if out.chars().count() > MAX_CLIP {
        out = out.chars().take(MAX_CLIP - 1).chain(['…']).collect();
    }
    out
}

/// Vrai si ouvrir ce fichier lance un programme : l'étiquette le dit, car un nom ou une
/// icône peuvent imiter un document.
fn runs(name: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "appref-ms",
        "bat",
        "chm",
        "cmd",
        "com",
        "cpl",
        "exe",
        "hta",
        "jar",
        "js",
        "jse",
        "lnk",
        "msc",
        "msi",
        "msix",
        "pif",
        "ps1",
        "reg",
        "scr",
        "url",
        "vbe",
        "vbs",
        "wsf",
        "wsh",
    ];
    // Windows ignore les points et espaces finaux.
    let name = name.trim_end_matches(['.', ' ']);
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    extension.is_some_and(|e| PROGRAMS.contains(&e.as_str()))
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
                    dir: false,
                    score: 3900,
                },
                FileHit {
                    path: br"C:\b\fiche.txt".to_vec(),
                    dir: false,
                    score: 3800,
                },
            ],
            passages: &[Passage {
                path: br"C:\c\note.md".to_vec(),
                excerpt: "…fin de mois…".into(),
            }],
            history: None,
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
    fn typing_mistakes_and_synonyms_find_the_app() {
        let first = |q: &str| run(q, &Usage::default()).remove(0);
        assert_eq!(first("firefxo").title, "Firefox");
        assert_eq!(first("wrod").title, "Word");
        for q in ["éteindre", "power off"] {
            assert_eq!(first(q).action, Action::System(SystemCommand::ShutDown));
        }
        assert_eq!(first("reboot").title, "Reboot");
    }

    #[test]
    fn a_file_with_the_word_comes_before_a_typo() {
        let titles = |query: &str, file: &str| -> Vec<String> {
            let app = |name: &str| App {
                name: name.into(),
                id: name.into(),
            };
            let source = Sources {
                apps: &[app("Paint"), app("Notepad")],
                history: None,
                config: &Config::default(),
                usage: &Usage::default(),
                files: &[FileHit {
                    path: file.into(),
                    dir: false,
                    score: 4990,
                }],
                passages: &[],
                texts: Lang::Fr.texts(),
                now: 0,
            };
            let items = source.results(query);
            items.into_iter().take(2).map(|i| i.title).collect()
        };
        assert_eq!(titles("paie", "paie.pdf"), ["paie.pdf", "Paint"]);
        assert_eq!(titles("paie", "Fiche de paie.pdf")[1], "Paint");
        assert_eq!(titles("notes", "notes.txt"), ["notes.txt", "Notepad"]);
        assert_eq!(titles("reste", "reste.xlsx")[0], "reste.xlsx");
        assert_eq!(titles("piant", "copiants.txt"), ["Paint", "copiants.txt"]);
    }

    #[test]
    fn a_program_cannot_pass_for_a_document() {
        let texts = Lang::Fr.texts();
        let shown = |name: &str, dir| {
            let source = Sources {
                apps: &[],
                config: &Config::default(),
                usage: &Usage::default(),
                files: &[],
                passages: &[],
                history: None,
                texts,
                now: 0,
            };
            let item = source.file(name.as_bytes(), dir, None);
            (item.title, item.tag)
        };
        let name = format!("facture.pdf{}.EXE", " ".repeat(120));
        assert_eq!(
            shown(&name, false),
            ("facture.pdf .EXE".into(), texts.tag_program)
        );
        let (title, tag) = shown(&format!("{}.exe", "a".repeat(200)), false);
        assert!(title.ends_with(".exe") && title.chars().count() == MAX_TITLE);
        assert_eq!(tag, texts.tag_program);
        assert_eq!(shown("notes.txt", false).1, texts.tag_file);
        assert_eq!(shown("vieux.js", true).1, texts.tag_file);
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
    fn copied_texts_are_listed_and_searched() {
        let mut history = History::default();
        history.add("  Bonjour\n  à tous", 0);
        history.add("Au revoir", 5 * 3600);
        let shortcut = volt_core::snippets::TextShortcut::from_line("cdt, Cordialement");
        let config = Config {
            text_shortcuts: shortcut.into_iter().collect(),
            ..Config::default()
        };
        let texts = Lang::Fr.texts();
        let ask = |query: &str, history: Option<&History>| {
            Sources {
                apps: &[],
                config: &config,
                usage: &Usage::default(),
                files: &[],
                passages: &[],
                history,
                texts,
                now: 5 * 3600 + 120,
            }
            .results(query)
        };
        let all = ask("pp", Some(&history));
        let shown: Vec<_> = all.iter().map(|i| (&*i.title, &*i.subtitle)).collect();
        assert_eq!(
            shown,
            [
                ("Au revoir", "2 min"),
                ("Bonjour à tous", "5 h"),
                (texts.clipboard_clear, "")
            ]
        );
        assert!(all[2].action.needs_confirmation());
        let found = ask("Presse-Papiers bonjour", Some(&history));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].action, Action::Paste("  Bonjour\n  à tous".into()));
        assert_eq!(ask("pp rien", Some(&history))[0].action, Action::Nothing);
        assert_eq!(ask("cb", None)[0].action, Action::Settings);
        assert_eq!(ask("presse", None)[0].action, Action::Browse);
        assert_eq!(ask("ocr", None)[0].action, Action::ReadImage);
        assert_eq!(ask("texte de", None)[0].action, Action::ReadImage);
        assert!(
            !ask("texte", None)
                .iter()
                .any(|i| i.action == Action::ReadImage)
        );
        assert_eq!(ask("cdt", None)[0].title, "Cordialement");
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
