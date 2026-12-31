//! Transforme une saisie en résultats classés.

use volt_core::apps::App;
use volt_core::commands::SystemCommand;
use volt_core::config::Config;
use volt_core::fuzzy::Fuzzy;
use volt_core::history::{Entry, History};
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_core::{calc, text, units, web};
use volt_tools::{Act, Context, Line, Tool};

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
    /// Écrit ce texte dans la barre.
    Fill(String),
    /// Copie sans laisser de trace dans les historiques.
    CopySecret(String),
    /// Appli ou fichier à ouvrir en administrateur, avec l'accord de Windows.
    LaunchAsAdmin(App),
    OpenAsAdmin(Vec<u8>),
    /// Page des Paramètres ou du Panneau de configuration.
    SettingsPage(&'static str),
    /// Fenêtre à mettre au premier plan, ou à fermer.
    Switch(isize),
    CloseWindow(isize),
    /// Programme à arrêter, avec le numéro de ses processus.
    Stop(String, Vec<u32>),
    Volume(u8),
    /// Commande tapée par l'utilisateur.
    Shell(String),
    Ssh(String),
    /// Jeu Steam, par son numéro.
    Game(u32),
    /// Prévient après ce nombre de secondes.
    Timer(u32, String),
    CancelTimer(u64),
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
    /// Carré de cette couleur, en 0xRRVVBB.
    Color(u32),
    Emoji(&'static str),
}

impl IconKey {
    pub fn of_file(name: &str) -> Self {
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
            Self::SettingsPage(target) => Some(format!("page:{target}")),
            Self::Game(id) => Some(format!("game:{id}")),
            _ => None,
        }
    }

    pub fn needs_confirmation(&self) -> bool {
        match self {
            Self::System(command) => command.needs_confirmation(),
            Self::ClearHistory | Self::Stop(..) => true,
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

fn meaning_keyword(lang: volt_core::lang::Lang) -> &'static str {
    let tool = volt_tools::TOOLS.iter().find(|t| t.id == "meaning");
    tool.map_or("sens", |t| t.keyword(lang))
}

/// Chemin tapé dans la barre : « C:\\… », « ~\\… », « %APPDATA%… » ou « \\\\serveur ».
pub fn looks_like_path(query: &str) -> bool {
    let b = query.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && is_slash(b[2]);
    let home = b.first() == Some(&b'~') && b.get(1).is_none_or(|c| is_slash(*c));
    let variable = query
        .strip_prefix('%')
        .and_then(|r| r.split_once('%'))
        .is_some_and(|(name, _)| !name.is_empty() && !name.contains(' '));
    drive || home || variable || query.starts_with("\\\\")
}

fn is_slash(b: u8) -> bool {
    matches!(b, b'\\' | b'/')
}

/// Vrai si la réponse de cette extension arrive après coup.
fn asks_windows((tool, rest): (&Tool, &str)) -> bool {
    match tool.id {
        "windows" | "kill" | "bookmarks" | "ssh" => true,
        "ip" | "volume" => rest.is_empty(),
        _ => false,
    }
}

fn is_long(name: &str) -> bool {
    name.split_whitespace().count() > 2
}

/// Vrai si chaque mot de `query` commence un mot de `name`.
fn begins_words(name: &str, query: &str) -> bool {
    query.split_whitespace().all(|word| has_word(name, word))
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

/// Réponses des extensions qui interrogent Windows, arrivées après les autres.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// Demandées par un mot-clé ou un chemin : elles passent en premier.
    pub first: Vec<Item>,
    /// Trouvées en plus, comme un favori.
    pub more: Vec<Item>,
    /// Vrai une fois que Windows a répondu, même sans rien trouver.
    pub done: bool,
}

/// Minuteur en cours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub id: u64,
    pub label: String,
    /// En secondes, comme `Sources::now`.
    pub due: u64,
}

pub struct Sources<'a> {
    pub apps: &'a [App],
    pub config: &'a Config,
    pub usage: &'a Usage,
    pub files: &'a [FileHit],
    pub passages: &'a [Passage],
    /// Absent s'il est désactivé.
    pub history: Option<&'a History>,
    pub live: &'a Live,
    pub timers: &'a [Running],
    pub tools: &'a Context,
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

/// Saisie qui montre toutes les extensions.
const HELP: &str = "?";
/// Mots qui y mènent, sans rien cacher : une appli peut porter ce nom.
const HELP_WORDS: &[&str] = &["aide", "help", "extensions"];
/// Une recherche par le sens plus courte n'est pas lancée.
pub const MIN_MEANING: usize = 3;
const MAX_PAGES: usize = 3;
/// Une ou deux lettres désignent trop de réglages.
const MIN_PAGE_QUERY: usize = 3;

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
        if query == HELP {
            return self.help();
        }
        let called = volt_tools::called(query, &self.config.disabled_tools);
        let is_path = looks_like_path(query);
        // Lignes qui pourraient passer devant une appli ou un fichier de ce nom.
        let mut guesses = Vec::new();
        // Un mot-clé suivi d'autres mots est peut-être un nom : « volume 1.pdf ». Un signe, ou
        // un mot-clé seul, ne laisse pas de doute, sauf « jeu », trop courant.
        let doubtful = called.is_some_and(|(tool, rest)| {
            let by_sign = !query.starts_with(char::is_alphanumeric);
            !by_sign && (!rest.is_empty() || tool.id == "games")
        });
        let answers = if doubtful { &mut guesses } else { &mut items };
        if let Some((tool, rest)) = called {
            answers.extend(self.tool(tool, rest));
        } else {
            let found = volt_tools::recognized(query, self.tools, &self.config.disabled_tools);
            answers.extend(found.into_iter().map(|line| self.line(line)));
        }
        answers.extend(self.live.first.iter().cloned());
        let unanswered =
            self.live.first.is_empty() && (is_path || called.is_some_and(asks_windows));
        if unanswered && !self.live.done {
            // Entrée ne doit pas envoyer un nom de serveur ou de dossier à un moteur de
            // recherche avant que Windows n'ait répondu.
            answers.push(self.message(self.texts.one_moment, "", "", Action::Nothing));
        }
        items.extend(self.answer(query));
        items.extend(self.text_shortcut(query));
        let address = web::as_address(query).map(|url| {
            let title = format!("{} {query}", self.texts.open_address);
            self.web(&title, url)
        });
        if query.contains("://") {
            items.extend(address);
        } else {
            guesses.extend(address);
        }
        let shortcut = web::match_shortcut(&self.config.web_shortcuts, query).and_then(|(s, q)| {
            Some(self.web(&format!("{} : {q}", s.name), web::build_url(&s.url, q)?))
        });
        if shortcut.is_none() && called.is_none() {
            let built_in = web::match_built_in(query);
            guesses.extend(built_in.map(|(name, url)| self.web(name, url)));
        }
        items.extend(shortcut);

        let mut ranked = self.apps_and_commands(query);
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
        let mut files = self.files();
        // Une faute de frappe n'est cherchée que si rien ne correspond : elle rapproche aussi
        // des mots sans rapport, comme « paie » et « Paint ». Elle passe donc après les
        // fichiers si l'un d'eux contient bien ce mot.
        let mut typos = Vec::new();
        if ranked.is_empty() {
            let fuzzy = Fuzzy::new(query);
            typos = self.named_like(query, |name| fuzzy.is_typo_of(name).then_some(1));
            if !files.iter().any(|f| has_word(&f.title, query)) {
                ranked.append(&mut typos);
            }
        }
        let items_of = |found: Vec<(f64, Item)>| -> Vec<Item> {
            found.into_iter().take(MAX_APPS).map(|(_, i)| i).collect()
        };
        let mut apps = items_of(ranked);
        let mut pages = match called {
            None => self.pages(query, MAX_PAGES),
            Some(_) => Vec::new(),
        };
        if !guesses.is_empty() {
            // Une appli ou un fichier qui porte vraiment ce nom reste devant.
            let named = |list: &mut Vec<Item>| -> Vec<Item> {
                list.extract_if(.., |i| begins_words(&i.title, query))
                    .collect()
            };
            items.extend(named(&mut apps));
            items.extend(named(&mut files));
            items.append(&mut guesses);
        }
        let had_apps = !apps.is_empty();
        items.append(&mut apps);
        // Un mot-clé seul rappelle comment s'en servir, sans cacher une appli de ce nom.
        if let Some((tool, "")) = called
            && self.live.first.is_empty()
        {
            items.push(self.reminder(tool));
        }
        if HELP_WORDS.contains(&text::fold(query).as_str()) {
            let title = self.texts.all_tools;
            let fill = Action::Fill(HELP.into());
            items.push(self.message(title, HELP, self.texts.tag_tool, fill));
        }
        // Un réglage ne passe avant les fichiers que si la saisie est exactement son nom.
        let exact = |i: &Item| text::fold(&i.title) == text::fold(query);
        if !had_apps && pages.first().is_some_and(exact) {
            // Un dossier de ce nom exact reste devant.
            items.extend(files.extract_if(.., |f| exact(f)));
            items.push(pages.remove(0));
        }
        items.append(&mut files);
        items.append(&mut pages);
        items.extend(self.live.more.iter().cloned());
        items.extend(items_of(typos));
        items.extend(self.passages());

        // Jamais lancée d'elle-même : c'est à l'utilisateur de la demander.
        if self.config.meaning && called.is_none() && query.split_whitespace().count() > 1 {
            let fill = Action::Fill(format!("{} {query}", meaning_keyword(self.texts.lang)));
            let title = format!("{} : {query}", self.texts.search_meaning);
            items.push(self.message(
                &text::display_safe(&title),
                "",
                self.texts.tag_content,
                fill,
            ));
        }

        // Toujours en dernier : la recherche web reste accessible sans gêner. Une commande, un
        // chemin ou un mot de passe n'ont rien à y faire.
        let private = is_path || called.is_some_and(|(tool, _)| tool.is_private());
        let fallback = web::build_url(&self.config.search_engine, query).filter(|_| !private);
        items.extend(
            fallback.map(|url| self.web(&format!("{} : {query}", self.texts.search_web), url)),
        );
        if items.is_empty() {
            items.push(match called {
                Some((tool, _)) if !unanswered => self.reminder(tool),
                _ => self.message(self.texts.nothing_found, "", "", Action::Nothing),
            });
        }
        items
    }

    fn help(&self) -> Vec<Item> {
        let t = self.texts;
        let off = |tool: &&Tool| !self.config.disabled_tools.iter().any(|id| id == tool.id);
        let mut items: Vec<Item> = volt_tools::TOOLS
            .iter()
            .filter(off)
            .map(|tool| self.reminder(tool))
            .collect();
        let own: Vec<(&str, &str)> = (self.config.web_shortcuts.iter())
            .map(|s| (s.keyword.as_str(), s.name.as_str()))
            .collect();
        let built_in = web::built_in().filter(|(key, _)| own.iter().all(|(k, _)| k != key));
        let row = |(key, name): (&str, &str)| {
            let action = Action::Fill(format!("{key} "));
            let about = format!("{key} … · {}", t.web_shortcut);
            self.message(&text::display_safe(name), &about, t.tag_web, action)
        };
        items.extend(own.iter().copied().map(row));
        items.extend(built_in.map(row));
        items
    }

    /// Rappel de ce que fait une extension, avec un exemple.
    fn reminder(&self, tool: &Tool) -> Item {
        let lang = self.texts.lang;
        let fill = Action::Fill(format!("{} ", tool.keyword(lang)));
        let example = format!("{} · {}", tool.sample(lang).trim_end(), tool.id);
        self.message(tool.title(lang), &example, self.texts.tag_tool, fill)
    }

    fn tool(&self, tool: &Tool, rest: &str) -> Vec<Item> {
        let t = self.texts;
        let mut items = Vec::new();
        match tool.id {
            "settings" => items = self.pages(rest, MAX_FILES),
            "shell" if !rest.is_empty() => {
                let action = Action::Shell(rest.into());
                let title = text::display_safe(rest);
                items.push(self.message(&title, t.run_command, t.tag_run, action));
            }
            "meaning" if !self.config.meaning => {
                items.push(self.message(t.meaning, t.meaning_off, t.settings, Action::Settings));
            }
            // Le module met un instant à répondre, plus la première fois.
            "meaning"
                if rest.chars().count() >= MIN_MEANING
                    && self.live.first.is_empty()
                    && !self.live.done =>
            {
                items.push(self.message(t.meaning_wait, "", t.tag_content, Action::Nothing));
            }
            "volume" => {
                if let Ok(level @ 0..=100) = rest.trim_end_matches(['%', ' ']).parse::<u8>() {
                    let title = format!("{} {level} %", t.set_volume);
                    items.push(self.message(&title, "", t.tag_command, Action::Volume(level)));
                }
            }
            "timer" if rest.is_empty() => {
                items.extend(self.timers.iter().map(|timer| {
                    let left = timer.due.saturating_sub(self.now);
                    let left = format!("{} {}:{:02}", t.timer_left, left / 60, left % 60);
                    let title = format!("{} : {}", t.cancel_timer, timer.label);
                    let action = Action::CancelTimer(timer.id);
                    self.message(&text::display_safe(&title), &left, t.tag_timer, action)
                }));
            }
            _ => {}
        }
        let lines = tool.run(rest, self.tools);
        items.extend(lines.into_iter().map(|line| self.line(line)));
        items
    }

    fn line(&self, line: Line) -> Item {
        let t = self.texts;
        let (tag, action) = match line.act {
            Act::Copy(text) => (t.tag_copy, Action::Copy(text.into_bytes())),
            Act::Paste(text) => (t.tag_paste, Action::Paste(text)),
            Act::CopySecret(text) => (t.tag_copy, Action::CopySecret(text)),
            Act::Fill(text) => (t.tag_tool, Action::Fill(text)),
            Act::Timer(seconds, label) => (t.tag_timer, Action::Timer(seconds, label)),
        };
        Item {
            icon: (line.swatch.map(IconKey::Color)).or(line.emoji.map(IconKey::Emoji)),
            ..self.message(
                &one_line(&line.title),
                &one_line(&line.subtitle),
                tag,
                action,
            )
        }
    }

    fn pages(&self, query: &str, limit: usize) -> Vec<Item> {
        if query.chars().count() < MIN_PAGE_QUERY
            || self.config.disabled_tools.iter().any(|id| id == "settings")
        {
            return Vec::new();
        }
        let t = self.texts;
        volt_tools::settings::search(query, t.lang, limit)
            .into_iter()
            .map(|p| self.message(p.name, "", t.tag_setting, Action::SettingsPage(p.target)))
            .collect()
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
        let mut found = self.named_like(query, |name| fuzzy.score(name));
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

    /// Dans un long nom de commande, des lettres éparses se trouvent toujours : il faut y
    /// taper des débuts de mots.
    fn named_like(
        &self,
        query: &str,
        mut score: impl FnMut(&str) -> Option<u32>,
    ) -> Vec<(f64, Item)> {
        let mut ranked = Vec::new();
        for app in self.apps {
            if let Some(score) = score(&app.name) {
                let action = Action::Launch(app.clone());
                let icon = Some(IconKey::App(app.clone()));
                let mut found = self.named(score, &app.name, self.texts.tag_app, action, icon);
                found.1.hints = self.texts.hints_app;
                ranked.push(found);
            }
        }
        for command in SystemCommand::ALL {
            let best = command
                .names()
                .into_iter()
                .filter(|n| !is_long(n) || begins_words(n, query))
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

    fn tools() -> Context {
        Context {
            lang: Lang::Fr,
            now: jiff::Zoned::default(),
            seed: [7; 32],
        }
    }

    const NOTHING: Live = Live {
        first: Vec::new(),
        more: Vec::new(),
        done: false,
    };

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
            live: &NOTHING,
            timers: &[],
            tools: &tools(),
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
                live: &NOTHING,
                timers: &[],
                tools: &tools(),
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
                live: &NOTHING,
                timers: &[],
                tools: &tools(),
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
                live: &NOTHING,
                timers: &[],
                tools: &tools(),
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

    #[test]
    fn extensions_answer_before_everything_else() {
        let u = Usage::default();
        let first = |q: &str| run(q, &u).remove(0);
        assert_eq!(first("base 255").title, "255");
        assert_eq!(first("#ff8800").icon, Some(IconKey::Color(0xFF8800)));
        assert_eq!(first("> dir").action, Action::Shell("dir".into()));
        assert_eq!(first("volume 40 %").action, Action::Volume(40));
        assert!(matches!(first("mdp").action, Action::CopySecret(_)));
        assert_eq!(
            first("minuteur 1 thé").action,
            Action::Timer(60, "thé".into())
        );
        assert_eq!(
            first("bluetooth").action,
            Action::SettingsPage("ms-settings:bluetooth")
        );
        assert_eq!(
            first("example.com").action,
            Action::OpenUrl("https://example.com".into())
        );
        assert!(matches!(first("so rust").action, Action::OpenUrl(_)));
        assert_eq!(first("ssh prod").action, Action::Nothing);
        assert_eq!(first(r"C:\Users\moi").action, Action::Nothing);
        for private in [
            "ssh prod",
            r"C:\Users\moi",
            r"\\serveur\a",
            "> dir",
            "mdp 20",
        ] {
            assert!(
                !run(private, &u)
                    .iter()
                    .any(|i| matches!(i.action, Action::OpenUrl(_)))
            );
        }
        // Un mot-clé ordinaire dans une phrase ne gêne pas.
        assert_eq!(run("de quoi", &u)[0].tag, Lang::Fr.texts().tag_file);
    }

    #[test]
    fn meaning_is_offered_but_never_started_alone() {
        let texts = Lang::Fr.texts();
        let ask = |query: &str, meaning: bool| {
            let config = Config {
                meaning,
                ..Config::default()
            };
            Sources {
                apps: &[],
                config: &config,
                usage: &Usage::default(),
                files: &[],
                passages: &[],
                history: None,
                live: &NOTHING,
                timers: &[],
                tools: &tools(),
                texts,
                now: 0,
            }
            .results(query)
        };
        let offered = Action::Fill("sens facture du garage".into());
        assert!(
            ask("facture du garage", true)
                .iter()
                .any(|i| i.action == offered)
        );
        assert!(
            !ask("facture du garage", false)
                .iter()
                .any(|i| i.action == offered)
        );
        assert!(
            !ask("facture", true)
                .iter()
                .any(|i| matches!(i.action, Action::Fill(_)))
        );
        assert_eq!(ask("sens facture", true)[0].title, texts.meaning_wait);
        assert_eq!(ask("sens facture", false)[0].action, Action::Settings);
    }

    #[test]
    fn help_lists_every_extension_and_fills_the_bar() {
        let help = run("?", &Usage::default());
        assert!(help.len() > volt_tools::TOOLS.len() + 40);
        assert_eq!(help[0].action, Action::Fill("fen ".into()));
        let alone = run("emoji", &Usage::default());
        assert!(
            alone
                .iter()
                .any(|i| i.action == Action::Fill("emoji ".into()))
        );
    }

    #[test]
    fn a_named_app_or_file_comes_before_a_guess() {
        let app = |name: &str| App {
            name: name.into(),
            id: name.into(),
        };
        let file = |path: &str| FileHit {
            path: path.into(),
            dir: false,
            score: 4000,
        };
        let first = |query: &str, apps: &[App], files: &[FileHit]| {
            let items = Sources {
                apps,
                config: &Config::default(),
                usage: &Usage::default(),
                files,
                passages: &[],
                history: None,
                live: &NOTHING,
                timers: &[],
                tools: &tools(),
                texts: Lang::Fr.texts(),
                now: 0,
            }
            .results(query);
            items[0].title.clone()
        };
        for (query, name) in [
            ("docker desktop", "Docker Desktop"),
            ("amazon music", "Amazon Music"),
            ("steam link", "Steam Link"),
            ("paint.net", "Paint.NET"),
            ("aide", "Aide"),
        ] {
            assert_eq!(first(query, &[app(name)], &[]), name);
        }
        for (query, name) in [
            ("documents", "Documents"),
            ("images", "Images"),
            ("musique", "Musique"),
            ("x files", "X-Files.mkv"),
            ("casse noisette", "Casse-noisette.mp3"),
            ("uuid generator", "uuid generator.txt"),
            ("volume 1", "Volume 1.pdf"),
            ("emoji pack", "emoji pack.zip"),
            ("kill bill", "Kill Bill.mkv"),
            ("ssh config", "ssh config.txt"),
            ("réseau", "Réseau"),
        ] {
            assert_eq!(first(query, &[], &[file(name)]), name, "{query}");
        }
        // Windows a répondu sans rien trouver : l'appli approchante passe devant.
        let nothing = Live {
            done: true,
            ..NOTHING
        };
        let found = |query: &str, apps: &[App]| {
            let source = Sources {
                apps,
                config: &Config::default(),
                usage: &Usage::default(),
                files: &[],
                passages: &[],
                history: None,
                live: &nothing,
                timers: &[],
                tools: &tools(),
                texts: Lang::Fr.texts(),
                now: 0,
            };
            source.results(query).remove(0).title
        };
        assert_eq!(found("win rar", &[app("WinRAR")]), "WinRAR");
        assert_eq!(found("ssh a b", &[]), Lang::Fr.texts().nothing_found);
        // Une extension privée sans réponse dit comment s'en servir.
        assert_eq!(found("mdp wifi", &[]), "Mot de passe au hasard");
    }
}
