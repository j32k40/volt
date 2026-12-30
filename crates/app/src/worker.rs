//! Fil de travail : applis, recherche, icônes et exécution des actions.

use crate::storage::Storage;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use volt::engine::{Action, Item, Sources};
use volt_core::apps::App;
use volt_core::config::Config;
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_platform_windows::{Result, apps, com::Com, icon::Icon, shell, system};

const ICON_SIZE: i32 = 56;
const MAX_ICONS: usize = 256;
/// La liste des applis est relue si la dernière lecture est plus ancienne.
const APPS_MAX_AGE: Duration = Duration::from_secs(60);

pub enum Request {
    /// La barre vient de s'ouvrir : bon moment pour actualiser les applis.
    Opened,
    Search(u64, String),
    Run(Action),
}

pub enum Reply {
    Results(u64, Vec<Item>),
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

pub fn start(
    storage: Storage,
    config: Config,
    texts: &'static Texts,
    latest: Latest,
    reply: impl Fn(Reply) + Send + 'static,
) -> std::io::Result<Sender<Request>> {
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

    fn search(&mut self, n: u64, text: &str) {
        let items = Sources {
            apps: &self.apps,
            config: &self.config,
            usage: &self.usage,
            texts: self.texts,
            now: now(),
        }
        .results(text);
        (self.reply)(Reply::Results(n, items.clone()));
        // Les résultats sont déjà affichés ; les icônes arrivent ensuite.
        for (row, item) in items.iter().enumerate() {
            let Action::Launch(app) = &item.action else {
                continue;
            };
            if !self.latest.is(n) {
                return;
            }
            if let Some(icon) = self.icon(app) {
                (self.reply)(Reply::Icon(n, row, icon));
            }
        }
    }

    fn icon(&mut self, app: &App) -> Option<Arc<Icon>> {
        if let Some(icon) = self.icons.get(&app.id) {
            return Some(icon.clone());
        }
        let icon = Arc::new(apps::icon(app, ICON_SIZE).ok()?);
        if self.icons.len() >= MAX_ICONS {
            self.icons.clear();
        }
        self.icons.insert(app.id.clone(), icon.clone());
        Some(icon)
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

fn execute(action: &Action) -> Result<()> {
    match action {
        Action::Launch(app) => apps::launch(app),
        Action::OpenUrl(url) => shell::open_url(url),
        Action::Copy(text) => shell::copy_text(text.as_bytes()),
        Action::System(command) => system::run(*command),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
