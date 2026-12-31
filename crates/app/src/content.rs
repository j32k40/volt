//! Service de contenu : indexe en arrière-plan les dossiers choisis.

use crate::names::background;
use crate::sense::Sense;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::{Duration, Instant};
use volt::engine::Passage;
use volt_core::config::Config;
use volt_core::extraction::{Extracted, Kind, Unavailable};
use volt_index_content::meaning::{self, At, Progress};
use volt_index_content::{
    ContentHit, ContentIndex, Images, Outcome, Scope, Step, concerns, is_inside, sync,
};
use volt_platform_windows::drives::{self, Event, Watch, Watcher};
use volt_platform_windows::sandbox::{Extractor, Failure, Helper, Limits};
use volt_platform_windows::{system, volumes};

/// Une rafale d'enregistrements ne déclenche qu'une seule mise à jour.
const QUIET: Duration = Duration::from_secs(15);
/// Un fichier modifié sans arrêt ne retarde pas les autres au-delà.
const MAX_WAIT: Duration = Duration::from_secs(120);
const BATTERY_CHECK: Duration = Duration::from_secs(30);
/// Si un document change pendant la lecture des images, elle s'arrête après ce délai pour le
/// laisser passer, puis reprend.
const IMAGES_TURN: Duration = Duration::from_secs(30);
/// Sans langue de reconnaissance, délai avant de vérifier si l'utilisateur en a ajouté une.
const OCR_CHECK: Duration = Duration::from_secs(60 * 60);
const MAX_PASSAGES: usize = 6;
/// Ressemblance minimale, de -1 à 1. Mesurée sur trente questions : 0,80 en général pour le
/// bon document, 0,76 au plus pour une question sans réponse.
const MIN_LIKENESS: f32 = 0.74;
/// Essais d'un document que l'extracteur n'arrive pas à traiter à temps.
const MAX_TRIES: u8 = 3;

/// Ce que l'utilisateur veut trouver par le contenu.
#[derive(Clone, PartialEq, Eq)]
pub struct Wanted {
    pub folders: Vec<PathBuf>,
    pub images: bool,
    pub meaning: bool,
}

impl From<&Config> for Wanted {
    fn from(config: &Config) -> Self {
        Self {
            folders: config.content_folders.iter().map(PathBuf::from).collect(),
            images: config.read_images,
            meaning: config.meaning,
        }
    }
}

enum Message {
    Wanted(Wanted),
    Changed,
    /// Ce dossier n'est plus surveillé.
    Lost(PathBuf),
    /// Un disque est apparu ou a disparu.
    Volumes,
}

#[derive(Clone)]
pub struct Content {
    index: Arc<OnceLock<ContentIndex>>,
    /// Dossiers actuels : un dossier retiré disparaît aussitôt des résultats.
    folders: Arc<RwLock<Vec<PathBuf>>>,
    sense: Arc<Sense>,
    tx: Sender<Message>,
}

impl Content {
    /// `data` est le dossier de Volt, qui n'est jamais indexé.
    pub fn start(
        data: PathBuf,
        dir: PathBuf,
        extractor: PathBuf,
        sense: Sense,
        wanted: Wanted,
    ) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let content = Self {
            index: Arc::default(),
            folders: Arc::new(RwLock::new(wanted.folders.clone())),
            sense: Arc::new(sense),
            tx,
        };
        let (index, tx) = (content.index.clone(), content.tx.clone());
        let sense = content.sense.clone();
        background("volt-content", move || {
            let Ok(opened) = ContentIndex::open(&dir) else {
                return;
            };
            if index.set(opened).is_err() {
                return;
            }
            let arrived = tx.clone();
            // En cas d'échec, un disque branché plus tard attendra le prochain
            // changement.
            let _ = volumes::on_change(move || {
                let _ = arrived.send(Message::Volumes);
            });
            let service = Service {
                index,
                data,
                extractor: Extractor::new(&extractor, Limits::default()).ok(),
                tries: RefCell::default(),
                no_ocr: Cell::new(None),
                images: Arc::new(AtomicBool::new(wanted.images)),
                sense,
                tx,
                rx,
            };
            service.run(wanted);
        })?;
        Ok(content)
    }

    pub fn set(&self, wanted: Wanted) {
        let mut folders = self.folders.write().unwrap_or_else(|e| e.into_inner());
        folders.clone_from(&wanted.folders);
        let _ = self.tx.send(Message::Wanted(wanted));
    }

    /// Lance le module qui comprend les phrases, à garder pour les recherches suivantes.
    pub fn start_sense(&self) -> Option<Helper> {
        self.sense.start(false)
    }

    /// Documents proches d'une idée.
    pub fn meaning(&self, query: &str, helper: &mut Helper) -> Meaning {
        let Some(index) = self.index.get() else {
            return Meaning::NotReady;
        };
        let Some(vectors) = self.sense.vectors(helper) else {
            return Meaning::NotReady;
        };
        let Some(vector) = helper.embed(&[query]).ok().and_then(|mut v| v.pop()) else {
            return Meaning::Broken;
        };
        let roots = self.roots();
        let keep = |path: &[u8]| roots.iter().any(|r| is_inside(path, r));
        let found = meaning::search(index, &vectors, &vector, MAX_PASSAGES, MIN_LIKENESS, &keep);
        let Ok(found) = found else {
            return Meaning::NotReady;
        };
        Meaning::Found {
            found: found.into_iter().map(passage).collect(),
            ready: vectors.known().len() as u64,
            total: index.len(),
        }
    }

    /// Efface ce qui a été préparé pour la recherche par le sens.
    pub fn forget_meaning(&self) -> std::io::Result<()> {
        self.sense.forget()
    }

    /// Copie de la liste : la garder verrouillée bloquerait les réglages.
    fn roots(&self) -> Vec<Vec<u8>> {
        let folders = self.folders.read().unwrap_or_else(|e| e.into_inner());
        folders
            .iter()
            .map(|f| volt_index_names::scan::to_bytes(f.as_os_str()))
            .collect()
    }

    pub fn search(&self, query: &str) -> Vec<Passage> {
        let roots = self.roots();
        let Some(index) = self.index.get().filter(|_| !roots.is_empty()) else {
            return Vec::new();
        };
        index
            .search(query, MAX_PASSAGES)
            .unwrap_or_default()
            .into_iter()
            .filter(|h| roots.iter().any(|r| is_inside(&h.path, r)))
            .map(passage)
            .collect()
    }
}

fn passage(hit: ContentHit) -> Passage {
    Passage {
        path: hit.path,
        excerpt: hit.excerpt,
    }
}

/// Réponse d'une recherche par le sens.
pub enum Meaning {
    Found {
        found: Vec<Passage>,
        /// Documents préparés, sur tous ceux de l'index.
        ready: u64,
        total: u64,
    },
    /// L'index ou les vecteurs ne sont pas encore ouverts.
    NotReady,
    /// Le module ne démarre pas, ou ne répond plus.
    Broken,
}

/// Ce qui s'est passé depuis le début de la dernière mise à jour.
#[derive(Default)]
struct News {
    wanted: Option<Wanted>,
    lost: Vec<PathBuf>,
    /// Une mise à jour est nécessaire.
    changed: bool,
}

impl News {
    fn add(&mut self, message: Message) {
        self.changed = true;
        match message {
            Message::Wanted(wanted) => self.wanted = Some(wanted),
            Message::Lost(folder) => self.lost.push(folder),
            Message::Changed | Message::Volumes => {}
        }
    }
}

struct Service {
    index: Arc<OnceLock<ContentIndex>>,
    data: PathBuf,
    /// Absent si le bac à sable est indisponible : PDF et Office sont alors ignorés.
    extractor: Option<Extractor>,
    /// Documents pas lus à temps, par empreinte, et nombre d'essais.
    tries: RefCell<HashMap<u64, u8>>,
    /// Dernière fois que Windows n'avait aucune langue de reconnaissance : inutile de
    /// réessayer avec chaque image.
    no_ocr: Cell<Option<Instant>>,
    /// Vrai si l'utilisateur veut trouver le texte des images.
    images: Arc<AtomicBool>,
    sense: Arc<Sense>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl Service {
    fn run(&self, mut wanted: Wanted) {
        let Some(index) = self.index.get() else {
            return;
        };
        let mut watchers = HashMap::new();
        self.watch(&wanted.folders, &mut watchers);
        let mut cleaned = false;
        loop {
            // Avant tout : la suite peut attendre des heures, par exemple sur batterie.
            if !wanted.meaning {
                let _ = self.sense.forget();
            }
            let news = RefCell::new(News::default());
            let images_since = Cell::new(None);
            let go_on = |step| {
                if !self.may_continue(&news) {
                    return false;
                }
                if step == Step::Documents {
                    return true;
                }
                let since = images_since.get().unwrap_or_else(Instant::now);
                images_since.set(Some(since));
                let must_yield = news.borrow().changed && since.elapsed() >= IMAGES_TURN;
                !must_yield && !self.lacks_ocr()
            };
            let extract = |kind, bytes: &[u8]| self.extract(kind, bytes);
            // Une erreur d'écriture (disque plein) sera retentée au prochain changement.
            let scope = Scope {
                folders: &wanted.folders,
                skip: &self.data,
                images: match wanted.images {
                    true if self.lacks_ocr() => Images::Keep,
                    true => Images::Read,
                    false => Images::Forget,
                },
                // Une fois par lancement, car cela réécrit une partie de l'index.
                clean: !cleaned,
            };
            let synced = sync(index, scope, &extract, &go_on);
            let done = synced.is_ok_and(|r| r.outcome != Outcome::Interrupted);
            cleaned |= done;
            if done && wanted.meaning {
                self.prepare(index, &news);
            }
            let mut news = news.into_inner();
            if !self.settle(&mut news) {
                return;
            }
            for folder in news.lost {
                watchers.remove(&folder);
            }
            if let Some(latest) = news.wanted {
                wanted = latest;
                self.images.store(wanted.images, Ordering::Relaxed);
                watchers.retain(|folder, _| wanted.folders.contains(folder));
            }
            // Un disque revenu est de nouveau surveillé.
            self.watch(&wanted.folders, &mut watchers);
        }
    }

    /// Prépare les documents pour la recherche par le sens. Le module n'est lancé que s'il
    /// en manque, et fermé aussitôt après.
    fn prepare(&self, index: &ContentIndex, news: &RefCell<News>) {
        let mut first = None;
        let vectors = self.sense.known().or_else(|| {
            first = self.sense.start(true);
            self.sense.vectors(first.as_ref()?)
        });
        let Some(vectors) = vectors else {
            return;
        };
        let helper = RefCell::new(first);
        let since = Instant::now();
        let go_on = |at| {
            // Sur batterie, l'attente peut durer : le modèle rend sa mémoire.
            if system::on_battery() {
                *helper.borrow_mut() = None;
            }
            // Un document qui change passe avant, comme pour les images, mais sans perdre
            // celui en cours.
            let must_yield =
                at == At::Document && news.borrow().changed && since.elapsed() >= IMAGES_TURN;
            !must_yield && self.may_continue(news)
        };
        // Vrai si le module tournait : c'est alors le document qui l'a fait échouer.
        let blame = Cell::new(false);
        let embed = |texts: &[&str]| {
            blame.set(false);
            let mut helper = helper.borrow_mut();
            if helper.is_none() {
                *helper = self.sense.start(true);
            }
            let running = helper.as_mut()?;
            // Le module a été remplacé : ses vecteurs ne se comparent plus aux anciens.
            if running.hello().model != vectors.model().hash {
                self.sense.vectors(running)?;
                news.borrow_mut().changed = true;
                return None;
            }
            blame.set(true);
            let found = running.embed(texts).ok();
            if found.is_none() {
                *helper = None;
            }
            found
        };
        let mut tries: HashMap<Vec<u8>, u8> = HashMap::new();
        // Ce qui manque encore sera repris au prochain changement, ou au prochain lancement.
        while let Ok(Progress::Failed(path, stamp)) =
            meaning::prepare(index, &vectors, &embed, &go_on)
        {
            if !blame.get() {
                return;
            }
            let count = tries.entry(path.clone()).or_default();
            *count += 1;
            if *count < MAX_TRIES {
                continue;
            }
            // Le document est-il en cause, ou plus rien ne marche, faute de mémoire par
            // exemple ? Un lot ordinaire de même taille le dit.
            let text = "mot ".repeat(250);
            let works = embed(&[text.as_str(); 16]).is_some();
            // Retenu sans passage, il ne bloque plus les suivants.
            if !works || vectors.put(&path, stamp, &[]).is_err() {
                return;
            }
        }
    }

    fn lacks_ocr(&self) -> bool {
        self.no_ocr.get().is_some_and(|at| at.elapsed() < OCR_CHECK)
    }

    fn extract(&self, kind: Kind, bytes: &[u8]) -> Extracted {
        if kind == Kind::Image && self.lacks_ocr() {
            return Err(Unavailable);
        }
        let extractor = self.extractor.as_ref().ok_or(Unavailable)?;
        match extractor.extract(kind, bytes) {
            Ok(text) => Ok(text),
            Err(Failure::Sandbox(_)) => Err(Unavailable),
            Err(Failure::NoOcr) => {
                self.no_ocr.set(Some(Instant::now()));
                Err(Unavailable)
            }
            Err(Failure::TimedOut) => {
                // Machine chargée, ou document qui bloque l'extracteur : seul le nombre
                // d'essais les distingue.
                let mut hasher = DefaultHasher::new();
                bytes.hash(&mut hasher);
                let mut tries = self.tries.borrow_mut();
                let count = tries.entry(hasher.finish()).or_default();
                *count += 1;
                if *count < MAX_TRIES {
                    Err(Unavailable)
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Attend qu'une mise à jour soit utile, puis que les changements se calment.
    /// Une nouvelle liste de dossiers n'attend pas. `false` si Volt se ferme.
    fn settle(&self, news: &mut News) -> bool {
        if !news.changed {
            let Ok(message) = self.rx.recv() else {
                return false;
            };
            news.add(message);
        }
        let start = Instant::now();
        while news.wanted.is_none() && start.elapsed() < MAX_WAIT {
            match self.rx.recv_timeout(QUIET) {
                Ok(message) => news.add(message),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        true
    }

    /// Attend tant que l'ordinateur est sur batterie. S'arrête si les dossiers
    /// changent, pour repartir avec la nouvelle liste.
    fn may_continue(&self, news: &RefCell<News>) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(message) => {
                    news.borrow_mut().add(message);
                    if news.borrow().wanted.is_some() {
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

    /// Surveille les dossiers qui ne le sont pas encore.
    fn watch(&self, folders: &[PathBuf], watchers: &mut HashMap<PathBuf, Watcher>) {
        for folder in folders {
            if !watchers.contains_key(folder)
                && let Some(watcher) = self.watch_one(folder)
            {
                watchers.insert(folder.clone(), watcher);
            }
        }
    }

    fn watch_one(&self, folder: &Path) -> Option<Watcher> {
        let (tx, index) = (self.tx.clone(), self.index.clone());
        let (data, root) = (self.data.clone(), folder.to_owned());
        let images = self.images.clone();
        drives::watch(folder, Watch::Contents, move |event| {
            let message = match event {
                Event::Changes(changes) => {
                    let Some(index) = index.get() else { return };
                    // La plupart des changements ne concernent aucun document.
                    let images = images.load(Ordering::Relaxed);
                    let matters = |c| concerns(index, &root, &data, images, c);
                    if !changes.iter().any(matters) {
                        return;
                    }
                    Message::Changed
                }
                Event::Overflow => Message::Changed,
                Event::Lost | Event::Released => Message::Lost(root.clone()),
            };
            let _ = tx.send(message);
        })
        .ok()
    }
}
