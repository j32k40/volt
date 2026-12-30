//! Service des noms de fichiers : index partagé, tenu à jour en continu.

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use volt::engine::FileHit;
use volt_core::files::Change;
use volt_index_names::NameIndex;
use volt_index_names::scan::{commit, prepare, scan, to_bytes};
use volt_platform_windows::drives::{self, Event, Watch, Watcher};
use volt_platform_windows::system;

/// Délai entre deux relectures complètes, même si le disque est très actif.
const MIN_RESCAN: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
pub struct Names(Arc<RwLock<NameIndex>>);

impl Names {
    pub fn start(file: PathBuf) -> std::io::Result<Self> {
        let names = Self::default();
        let shared = names.clone();
        std::thread::Builder::new()
            .name("volt-names".into())
            .spawn(move || {
                Service {
                    names: shared,
                    file,
                }
                .run()
            })?;
        Ok(names)
    }

    /// `None` si la recherche a été annulée.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<FileHit>> {
        let index = self.0.read().unwrap_or_else(|e| e.into_inner());
        let hits = index.search(query, limit, cancelled)?;
        Some(
            hits.into_iter()
                .filter_map(|h| {
                    Some(FileHit {
                        path: index.path(h.id)?,
                        score: h.score,
                    })
                })
                .collect(),
        )
    }

    fn replace(&self, index: NameIndex) {
        let old = std::mem::replace(&mut *self.write(), index);
        // Libéré hors du verrou : cela prend du temps sur un gros index.
        drop(old);
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, NameIndex> {
        self.0.write().unwrap_or_else(|e| e.into_inner())
    }
}

struct Service {
    names: Names,
    file: PathBuf,
}

type Message = (PathBuf, Event);

impl Service {
    fn run(self) {
        // L'index de la dernière fois sert tout de suite, le temps de tout relire.
        if let Ok(bytes) = std::fs::read(&self.file)
            && let Ok(index) = NameIndex::load(&bytes)
        {
            self.names.replace(index);
        }
        let (tx, rx) = channel();
        // Surveiller avant de parcourir : aucun changement ne passe entre les deux.
        let drives = drives::local();
        let _watchers: Vec<Watcher> = drives.iter().filter_map(|d| watch(d, &tx)).collect();
        loop {
            self.rescan(&drives);
            let done = Instant::now();
            if !self.follow(&rx) {
                return;
            }
            // Un disque très actif ne doit pas provoquer des relectures en boucle.
            std::thread::sleep(MIN_RESCAN.saturating_sub(done.elapsed()));
        }
    }

    fn rescan(&self, drives: &[PathBuf]) {
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
        let mut index = NameIndex::new();
        for drive in drives {
            // Index plein (plus de 2 milliards de noms) : on garde ce qui tient.
            if scan(&mut index, drive, threads, &|| true).is_err() {
                break;
            }
        }
        index.shrink();
        self.names.replace(index);
        self.save();
    }

    /// Applique les changements jusqu'à ce qu'une relecture soit nécessaire.
    /// `false` si plus aucun disque n'est surveillé.
    fn follow(&self, rx: &Receiver<Message>) -> bool {
        // Attente bloquante : aucun réveil quand le disque ne bouge pas.
        while let Ok((drive, event)) = rx.recv() {
            match event {
                Event::Changes(changes) => self.apply(changes),
                Event::Overflow => return true,
                Event::Lost => {
                    let mut index = self.names.write();
                    if let Some(id) = index.find_path(&to_bytes(drive.as_os_str())) {
                        index.remove(id);
                    }
                }
            }
        }
        false
    }

    fn apply(&self, changes: Vec<Change>) {
        let mut queue = VecDeque::from(changes);
        while let Some(change) = queue.pop_front() {
            let ready = prepare(change);
            // Verrou pris par changement : une recherche n'attend jamais longtemps.
            if let Ok(Some(again)) = commit(&mut self.names.write(), ready) {
                queue.push_front(again);
            }
        }
        let compacted = {
            let index = self.names.0.read().unwrap_or_else(|e| e.into_inner());
            index.is_fragmented().then(|| index.compact())
        };
        // Seul ce fil modifie l'index : rien n'a changé depuis la lecture.
        if let Some(index) = compacted {
            self.names.replace(index);
        }
    }

    fn save(&self) {
        let temp = self.file.with_extension("tmp");
        let index = self.names.0.read().unwrap_or_else(|e| e.into_inner());
        let written = File::create(&temp).and_then(|f| {
            index.save(BufWriter::new(&f))?;
            f.sync_all()
        });
        drop(index);
        // Un échec est sans gravité : l'index sera relu au prochain lancement.
        let _ = match written {
            Ok(()) => std::fs::rename(&temp, &self.file),
            Err(_) => std::fs::remove_file(&temp),
        };
    }
}

fn watch(drive: &Path, tx: &Sender<Message>) -> Option<Watcher> {
    let (tx, root) = (tx.clone(), drive.to_owned());
    drives::watch(drive, Watch::Names, move |event| {
        let _ = tx.send((root.clone(), event));
    })
    .ok()
}

/// Attend qu'il n'arrive plus rien pendant `quiet`. `None` si l'émetteur a disparu.
pub fn settle<T>(rx: &Receiver<T>, quiet: Duration) -> Option<Vec<T>> {
    let mut got = vec![rx.recv().ok()?];
    loop {
        match rx.recv_timeout(quiet) {
            Ok(m) => got.push(m),
            Err(RecvTimeoutError::Timeout) => return Some(got),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Mis en commun avec le service de contenu : fil en arrière-plan.
pub fn background(name: &str, run: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            system::enter_background();
            run();
        })
        .map(|_| ())
}
