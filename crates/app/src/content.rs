//! Service de contenu : indexe en arrière-plan les dossiers choisis.

use crate::names::{background, settle};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;
use volt::engine::Passage;
use volt_core::extraction::Unavailable;
use volt_index_content::{ContentIndex, sync};
use volt_platform_windows::drives::{self, Event, Watch, Watcher};
use volt_platform_windows::sandbox::{Extractor, Limits};
use volt_platform_windows::system;

/// Une rafale d'enregistrements ne déclenche qu'une seule mise à jour.
const QUIET: Duration = Duration::from_secs(15);
const BATTERY_CHECK: Duration = Duration::from_secs(30);
const MAX_PASSAGES: usize = 6;

enum Message {
    Folders(Vec<PathBuf>),
    Changed,
}

#[derive(Clone)]
pub struct Content {
    index: Arc<OnceLock<ContentIndex>>,
    /// Dossiers actuels : un dossier retiré disparaît aussitôt des résultats.
    folders: Arc<RwLock<Vec<PathBuf>>>,
    tx: Sender<Message>,
}

impl Content {
    pub fn start(dir: PathBuf, extractor: PathBuf, folders: Vec<PathBuf>) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let content = Self {
            index: Arc::default(),
            folders: Arc::new(RwLock::new(folders.clone())),
            tx,
        };
        let (index, tx) = (content.index.clone(), content.tx.clone());
        background("volt-content", move || {
            let Ok(opened) = ContentIndex::open(&dir) else {
                return;
            };
            let service = Service {
                index: index.get_or_init(|| opened),
                extractor: Extractor::new(&extractor, Limits::default()).ok(),
                tx,
                rx,
            };
            service.run(folders);
        })?;
        Ok(content)
    }

    pub fn set_folders(&self, folders: Vec<PathBuf>) {
        folders.clone_into(&mut self.folders.write().unwrap_or_else(|e| e.into_inner()));
        let _ = self.tx.send(Message::Folders(folders));
    }

    pub fn search(&self, query: &str) -> Vec<Passage> {
        let folders = self.folders.read().unwrap_or_else(|e| e.into_inner());
        let Some(index) = self.index.get().filter(|_| !folders.is_empty()) else {
            return Vec::new();
        };
        let roots: Vec<Vec<u8>> = folders
            .iter()
            .map(|f| volt_index_names::scan::to_bytes(f.as_os_str()))
            .collect();
        index
            .search(query, MAX_PASSAGES)
            .unwrap_or_default()
            .into_iter()
            .filter(|h| roots.iter().any(|r| h.path.starts_with(r)))
            .map(|h| Passage {
                path: h.path,
                excerpt: h.excerpt,
            })
            .collect()
    }
}

struct Service<'a> {
    index: &'a ContentIndex,
    /// Absent si le bac à sable est indisponible : PDF et Office sont alors ignorés.
    extractor: Option<Extractor>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl Service<'_> {
    fn run(&self, mut folders: Vec<PathBuf>) {
        let mut _watchers = self.watch(&folders);
        loop {
            let news = std::cell::RefCell::new(Vec::new());
            let go_on = || self.may_continue(&news);
            let extract = |kind, bytes: &[u8]| {
                let extractor = self.extractor.as_ref().ok_or(Unavailable)?;
                extractor.extract(kind, bytes).map_err(|_| Unavailable)
            };
            // Une erreur d'écriture (disque plein) sera retentée au prochain changement.
            let _ = sync(self.index, &folders, &extract, &go_on);
            let mut news = news.into_inner();
            if !news.iter().any(|m| matches!(m, Message::Folders(_))) {
                let Some(more) = settle(&self.rx, QUIET) else {
                    return;
                };
                news.extend(more);
            }
            let latest = news.into_iter().rev().find_map(|m| match m {
                Message::Folders(f) => Some(f),
                Message::Changed => None,
            });
            if let Some(latest) = latest {
                folders = latest;
                _watchers = self.watch(&folders);
            }
        }
    }

    /// Attend tant que l'ordinateur est sur batterie. S'arrête si les dossiers
    /// changent, pour repartir avec la nouvelle liste.
    fn may_continue(&self, news: &std::cell::RefCell<Vec<Message>>) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(m) => {
                    let restart = matches!(m, Message::Folders(_));
                    news.borrow_mut().push(m);
                    if restart {
                        return false;
                    }
                }
                Err(TryRecvError::Disconnected) => return false,
                Err(TryRecvError::Empty) if system::on_battery() => {
                    std::thread::sleep(BATTERY_CHECK)
                }
                Err(TryRecvError::Empty) => return true,
            }
        }
    }

    fn watch(&self, folders: &[PathBuf]) -> Vec<Watcher> {
        let one = |folder: &Path| {
            let tx = self.tx.clone();
            drives::watch(folder, Watch::Contents, move |event| {
                if !matches!(event, Event::Lost) {
                    let _ = tx.send(Message::Changed);
                }
            })
            .ok()
        };
        folders.iter().filter_map(|f| one(f)).collect()
    }
}
