//! Fil de travail : applis, recherche, icônes et exécution des actions.

use crate::content::Content;
use crate::names::Names;
use crate::storage::Storage;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use volt::engine::{Action, FILE_CANDIDATES, FileHit, Item, Passage, Sources};
use volt_core::apps::App;
use volt_core::config::Config;
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_platform_windows::{Result, apps, com::Com, icon, icon::Icon, shell, system};

const ICON_SIZE: i32 = 56;
const MAX_ICONS: usize = 256;
/// La liste des applis est relue si la dernière lecture est plus ancienne.
const APPS_MAX_AGE: Duration = Duration::from_secs(60);
/// Une ou deux lettres se trouvent dans presque tous les documents.
const MIN_CONTENT_QUERY: usize = 3;

pub enum Request {
    /// La barre vient de s'ouvrir : bon moment pour actualiser les applis.
    Opened,
    Search(u64, String),
    Run(Action),
    /// Réglages modifiés, à enregistrer et à appliquer.
    Configure(Box<Config>, &'static Texts),
}

pub enum Reply {
    /// Résultats d'une frappe. Une seconde réponse complète la première avec les
    /// passages trouvés dans les documents.
    Results {
        n: u64,
        items: Vec<Item>,
        icons: Vec<Option<Arc<Icon>>>,
        refined: bool,
    },
    /// Icône de la ligne indiquée, pour la recherche indiquée.
    Icon(u64, usize, Arc<Icon>),
    Failed(String),
}

/// Numéro de la dernière frappe : tout travail plus ancien est abandonné.
#[derive(Clone, Default)]
pub struct Latest(Arc<AtomicU64>);

impl Latest {
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn is(&self, n: u64) -> bool {
        self.0.load(Ordering::Relaxed) == n
    }
}

pub fn folders(config: &Config) -> Vec<PathBuf> {
    config.content_folders.iter().map(PathBuf::from).collect()
}

pub fn start(
    storage: Storage,
    config: Config,
    texts: &'static Texts,
    latest: Latest,
    reply: impl Fn(Reply) + Send + 'static,
) -> std::io::Result<Sender<Request>> {
    let names = Names::start(storage.names_index())?;
    let content = Content::start(
        storage.content_index(),
        storage.extractor(),
        folders(&config),
    )?;
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("volt-worker".into())
        .spawn(move || {
            let _com = match Com::init() {
                Ok(com) => com,
                Err(e) => return reply(Reply::Failed(e.message())),
            };
            let usage = storage.usage();
            let mut worker = Worker {
                storage,
                config,
                texts,
                latest,
                reply,
                usage,
                names,
                content,
                apps: Vec::new(),
                apps_read: None,
                icons: HashMap::new(),
            };
            worker.refresh_apps();
            worker.serve(rx);
        })?;
    Ok(tx)
}

struct Worker<F> {
    storage: Storage,
    config: Config,
    texts: &'static Texts,
    latest: Latest,
    reply: F,
    usage: Usage,
    names: Names,
    content: Content,
    apps: Vec<App>,
    apps_read: Option<Instant>,
    icons: HashMap<String, Arc<Icon>>,
}

impl<F: Fn(Reply)> Worker<F> {
    fn serve(&mut self, requests: Receiver<Request>) {
        for request in requests {
            match request {
                Request::Opened => {
                    if self.apps_read.is_none_or(|t| t.elapsed() > APPS_MAX_AGE) {
                        self.refresh_apps();
                    }
                }
                Request::Search(n, text) if self.latest.is(n) => self.search(n, &text),
                Request::Search(..) => {}
                Request::Run(action) => self.run(&action),
                Request::Configure(config, texts) => self.configure(*config, texts),
            }
        }
    }

    fn refresh_apps(&mut self) {
        match apps::list() {
            Ok(list) => {
                self.apps = list;
                self.apps_read = Some(Instant::now());
            }
            Err(e) => (self.reply)(Reply::Failed(e.message())),
        }
    }

    fn configure(&mut self, config: Config, texts: &'static Texts) {
        if config.content_folders != self.config.content_folders {
            self.content.set_folders(folders(&config));
        }
        let startup = config.start_with_windows != self.config.start_with_windows;
        let saved = self.storage.save_config(&config).map_err(|e| e.to_string());
        let applied = if startup {
            system::set_start_with_windows(config.start_with_windows).map_err(|e| e.message())
        } else {
            Ok(())
        };
        if let Err(why) = saved.and(applied) {
            (self.reply)(Reply::Failed(why));
        }
        self.config = config;
        self.texts = texts;
    }

    fn search(&mut self, n: u64, text: &str) {
        let latest = self.latest.clone();
        let Some(files) = self.names.search(text, FILE_CANDIDATES, &|| !latest.is(n)) else {
            return;
        };
        let mut items = self.items(text, &files, &[]);
        self.answer(n, &items, false);
        if text.trim().chars().count() >= MIN_CONTENT_QUERY && self.latest.is(n) {
            let passages = self.content.search(text);
            if !passages.is_empty() {
                items = self.items(text, &files, &passages);
                self.answer(n, &items, true);
            }
        }
        // Les résultats sont déjà affichés ; les icônes manquantes arrivent ensuite.
        for (row, item) in items.iter().enumerate() {
            if !self.latest.is(n) {
                return;
            }
            if let Some(key) = icon_key(&item.action)
                && !self.icons.contains_key(&key)
                && let Ok(icon) = load_icon(&item.action)
            {
                let icon = Arc::new(icon);
                if self.icons.len() >= MAX_ICONS {
                    self.icons.clear();
                }
                self.icons.insert(key, icon.clone());
                (self.reply)(Reply::Icon(n, row, icon));
            } else if let Some(icon) = icon_key(&item.action).and_then(|k| self.icons.get(&k)) {
                (self.reply)(Reply::Icon(n, row, icon.clone()));
            }
        }
    }

    fn items(&self, text: &str, files: &[FileHit], passages: &[Passage]) -> Vec<Item> {
        Sources {
            apps: &self.apps,
            config: &self.config,
            usage: &self.usage,
            files,
            passages,
            texts: self.texts,
            now: now(),
        }
        .results(text)
    }

    fn answer(&self, n: u64, items: &[Item], refined: bool) {
        let icons = items
            .iter()
            .map(|i| icon_key(&i.action).and_then(|k| self.icons.get(&k).cloned()))
            .collect();
        (self.reply)(Reply::Results {
            n,
            items: items.to_vec(),
            icons,
            refined,
        });
    }

    fn run(&mut self, action: &Action) {
        if let Err(e) = execute(action) {
            return (self.reply)(Reply::Failed(e.message()));
        }
        if let Some(id) = action.usage_id() {
            self.usage.record(&id, now());
            if let Err(e) = self.storage.save_usage(&self.usage) {
                (self.reply)(Reply::Failed(e.to_string()));
            }
        }
    }
}

/// Les fichiers d'un même type partagent une icône, sauf ceux qui portent la leur.
fn icon_key(action: &Action) -> Option<String> {
    match action {
        Action::Launch(app) => Some(format!("app:{}", app.id)),
        Action::Open(path) => {
            let path = String::from_utf8_lossy(path).to_lowercase();
            let name = path.rsplit('\\').next().unwrap_or(&path);
            Some(match name.rsplit_once('.') {
                Some((_, "exe" | "lnk" | "ico" | "url" | "cur")) | None => format!("path:{path}"),
                Some((_, ext)) => format!("ext:{ext}"),
            })
        }
        _ => None,
    }
}

fn load_icon(action: &Action) -> Result<Icon> {
    match action {
        Action::Launch(app) => apps::icon(app, ICON_SIZE),
        Action::Open(path) => icon::of_path(path, ICON_SIZE),
        _ => Err(volt_platform_windows::Error::empty()),
    }
}

fn execute(action: &Action) -> Result<()> {
    match action {
        Action::Launch(app) => apps::launch(app),
        Action::Open(path) => shell::open_path(path),
        Action::Reveal(path) => shell::reveal(path),
        Action::OpenUrl(url) => shell::open_url(url),
        Action::Copy(text) => shell::copy_text(text),
        Action::System(command) => system::run(*command),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
