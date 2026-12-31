//! Service des noms de fichiers : index partagé, tenu à jour en continu.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use volt::engine::FileHit;
use volt_core::files::Change;
use volt_core::volume::{Position, Request};
use volt_index_names::scan::{commit, prepare, scan, to_bytes};
use volt_index_names::{NameIndex, volume};
use volt_platform_windows::drives::{self, Event, Watch, Watcher};
use volt_platform_windows::{com::Com, service, shell, system};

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
/// Position du journal de chaque disque lu par le service NTFS.
type Positions = HashMap<u8, Position>;

/// Lettre d'une racine comme « C:\\ ».
fn letter(drive: &Path) -> Option<u8> {
    drive
        .to_str()?
        .bytes()
        .next()
        .filter(u8::is_ascii_uppercase)
}

impl Service {
    fn run(self) {
        // L'index de la dernière fois sert tout de suite, le temps de tout relire.
        let loaded = fs::read(&self.file)
            .ok()
            .and_then(|bytes| NameIndex::load(&bytes).ok())
            .map(|index| self.names.replace(index))
            .is_some();
        let (tx, rx) = channel();
        // Surveiller avant de parcourir : aucun changement ne passe entre les deux.
        let drives = drives::local();
        let _watchers: Vec<Watcher> = drives.iter().filter_map(|d| watch(d, &tx)).collect();
        let mut up_to_date = loaded && self.catch_up(&drives).is_ok();
        loop {
            if !up_to_date {
                self.rescan(&drives);
            }
            up_to_date = false;
            let done = Instant::now();
            if !self.follow(&rx) {
                return;
            }
            // Un disque très actif ne doit pas provoquer des relectures en boucle.
            std::thread::sleep(MIN_RESCAN.saturating_sub(done.elapsed()));
        }
    }

    /// Applique à l'index enregistré ce que le journal NTFS a noté depuis. Échoue
    /// si un seul disque n'a pas pu être rattrapé : tout est alors à relire.
    fn catch_up(&self, drives: &[PathBuf]) -> io::Result<()> {
        let mut positions = self.load_positions();
        let letters: Vec<u8> = drives.iter().filter_map(|d| letter(d)).collect();
        if letters.len() != drives.len()
            || letters.len() != positions.len()
            || !letters.iter().all(|l| positions.contains_key(l))
        {
            return Err(ErrorKind::NotFound.into());
        }
        let mut all = Vec::new();
        for (&drive, position) in &mut positions {
            let since = *position;
            let mut pipe = service::connect()?;
            Request::Changes { drive, since }.write(&mut pipe)?;
            let (changes, now) = volume::changes(&mut pipe)?;
            all.extend(changes);
            *position = now;
        }
        if !all.is_empty() {
            self.apply(all);
            self.save(&positions);
        }
        Ok(())
    }

    fn rescan(&self, drives: &[PathBuf]) {
        let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
        let mut index = NameIndex::new();
        let mut positions = Positions::new();
        for drive in drives {
            if let Some(letter) = letter(drive)
                && let Ok(position) = ask_list(&mut index, letter, threads)
            {
                positions.insert(letter, position);
                continue;
            }
            // Index plein (plus de 2 milliards de noms) : on garde ce qui tient.
            if scan(&mut index, drive, threads, &|| true).is_err() {
                break;
            }
        }
        index.shrink();
        self.names.replace(index);
        self.save(&positions);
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

    fn positions_file(&self) -> PathBuf {
        self.file.with_extension("journal")
    }

    /// Une ligne par disque : lettre, journal, position.
    fn load_positions(&self) -> Positions {
        let text = fs::read_to_string(self.positions_file()).unwrap_or_default();
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split(' ');
                let drive = parts.next()?.bytes().next()?;
                let journal = parts.next()?.parse().ok()?;
                let next = parts.next()?.parse().ok()?;
                Some((drive, Position { journal, next }))
            })
            .collect()
    }

    /// Un échec est sans gravité : l'index sera relu au prochain lancement.
    fn save(&self, positions: &Positions) {
        // D'abord oublier les positions : appliquées à un index plus ancien
        // qu'elles, elles cacheraient des changements.
        let known = self.positions_file();
        if let Err(e) = fs::remove_file(&known)
            && e.kind() != ErrorKind::NotFound
        {
            return;
        }
        let temp = self.file.with_extension("tmp");
        let index = self.names.0.read().unwrap_or_else(|e| e.into_inner());
        let written = File::create(&temp).and_then(|f| {
            index.save(BufWriter::new(&f))?;
            f.sync_all()
        });
        drop(index);
        if written
            .and_then(|()| fs::rename(&temp, &self.file))
            .is_err()
        {
            let _ = fs::remove_file(&temp);
            return;
        }
        let lines: String = positions
            .iter()
            .map(|(drive, p)| format!("{} {} {}\n", char::from(*drive), p.journal, p.next))
            .collect();
        let _ = fs::write(known, lines);
    }
}

/// Liste d'un disque par le service NTFS, s'il est installé.
fn ask_list(index: &mut NameIndex, drive: u8, threads: usize) -> io::Result<Position> {
    let mut pipe = service::connect()?;
    Request::List { drive }.write(&mut pipe)?;
    let position = volume::list(index, drive, &mut pipe)?;
    // NTFS ne donne qu'un nom par fichier. Or les programmes de Windows en ont
    // souvent deux, l'un dans WinSxS et l'autre, le seul utile, dans ces dossiers.
    if let Some(windows) = std::env::var_os("SystemRoot").map(PathBuf::from) {
        for name in ["System32", "SysWOW64"] {
            // La casse exacte des noms compte dans l'index.
            let Ok(dir) = windows.join(name).canonicalize() else {
                continue;
            };
            let dir = dir.to_string_lossy();
            let dir = dir.strip_prefix(r"\\?\").unwrap_or(&dir);
            if dir.as_bytes().first() == Some(&drive) {
                scan(index, Path::new(dir), threads, &|| true).map_err(io::Error::other)?;
            }
        }
    }
    Ok(position)
}

/// Installe ou retire le service NTFS. L'UAC demande l'accord de l'utilisateur :
/// un refus de sa part n'est pas une erreur.
pub fn change_service(program: PathBuf, install: bool) {
    let work = move || {
        let done = Com::init().and_then(|_com| service::change(&program, install));
        if let Err(e) = done
            && !service::was_cancelled(&e)
        {
            shell::show_error(&format!("Volt : {}", e.message()));
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("volt-uac".into())
        .spawn(work)
    {
        shell::show_error(&format!("Volt : {e}"));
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
