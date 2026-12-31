//! Service des noms de fichiers : index partagé, tenu à jour en continu.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use volt::engine::FileHit;
use volt_core::files::Change;
use volt_core::volume::{Position, Request};
use volt_index_names::scan::{
    Seen, commit, forget_orphans, forget_unseen, prepare, refresh, replayed, scan_shared,
};
use volt_index_names::{IndexFull, NameIndex, volume};
use volt_platform_windows::drives::{self, Event, Watch, Watcher};
use volt_platform_windows::ntfs::Root;
use volt_platform_windows::{com::Com, service, shell, system, volumes};

/// Délai entre deux relectures complètes. Il double tant que des changements se
/// perdent : un disque très actif ne doit pas provoquer des relectures en boucle.
const MIN_PAUSE: Duration = Duration::from_secs(60);
const MAX_PAUSE: Duration = Duration::from_secs(8 * 60);
/// Avec le service, attente avant de tout relire malgré tout, en 10 à 20 secondes.
const FULL_CHECK: Duration = Duration::from_secs(60 * 60);
/// Temps laissé à une éjection.
const EJECTION: Duration = Duration::from_secs(10);
/// Temps laissé à un disque qui vient d'apparaître ou de disparaître.
const SETTLE: Duration = Duration::from_secs(2);
/// Changements en attente au-delà desquels tout relire coûte moins cher.
const MAX_WAITING: usize = 100_000;
/// À l'ouverture de session, Windows peut lancer Volt avant son service.
const SERVICE_START: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Names {
    index: Arc<RwLock<NameIndex>>,
    tx: Sender<Message>,
}

enum Message {
    Drive(PathBuf, Event),
    /// Un disque est apparu ou a disparu.
    Volumes,
    /// Tout relire : le service NTFS vient d'être installé.
    Reread,
    /// La relecture lancée sur un autre fil est finie.
    Done,
}

/// Changements reçus et pas encore appliqués. Au-delà d'une limite, ils sont
/// remplacés par une seule relecture : la file ne peut pas remplir la mémoire.
#[derive(Default)]
struct Waiting {
    count: AtomicUsize,
    dropping: AtomicBool,
}

impl Names {
    /// `file` garde l'index d'un lancement à l'autre.
    pub fn start(file: Option<PathBuf>) -> std::io::Result<Self> {
        let (tx, rx) = channel();
        let names = Self {
            index: Arc::default(),
            tx,
        };
        let service = Service {
            index: names.index.clone(),
            tx: names.tx.clone(),
            rx,
            waiting: Arc::default(),
            file,
        };
        std::thread::Builder::new()
            .name("volt-names".into())
            .spawn(move || service.run())?;
        Ok(names)
    }

    /// Relit tous les disques, par le service NTFS s'il est installé.
    pub fn reread(&self) {
        let _ = self.tx.send(Message::Reread);
    }

    /// `None` si la recherche a été annulée.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<FileHit>> {
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        let hits = index.search(query, limit, cancelled)?;
        Some(
            hits.into_iter()
                .filter_map(|h| {
                    Some(FileHit {
                        path: index.path(h.id)?,
                        dir: index.is_dir(h.id),
                        score: h.score,
                    })
                })
                .collect(),
        )
    }
}

struct Service {
    index: Arc<RwLock<NameIndex>>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
    waiting: Arc<Waiting>,
    file: Option<PathBuf>,
}

type Watchers = HashMap<PathBuf, Watcher>;

/// État du suivi des disques.
struct Following {
    watchers: Watchers,
    /// Heure à laquelle réexaminer la liste des disques.
    look_again: Option<Instant>,
    /// Heure de la prochaine relecture complète, si des changements sont perdus.
    reread: Option<Instant>,
    /// Heure de la relecture faite même si rien ne semble perdu.
    full_check: Option<Instant>,
    /// Vrai si des changements ont été perdus pendant la relecture en cours.
    lost: bool,
    /// Fin de la dernière relecture, et délai avant la suivante.
    last: Instant,
    pause: Duration,
    /// Changements reçus pendant une relecture. Appliqués aussitôt, ils le sont de nouveau
    /// à la fin : un dossier a pu être lu juste avant de changer.
    replay: Option<Vec<Change>>,
}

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

/// Lectures simultanées. Mesuré sur Windows avec un disque froid : au-delà, le profil est
/// lu à peine plus vite, et le disque entier pas du tout.
const READERS: usize = 8;

/// Ajoute à l'index tout ce que contient `root`. Le processeur reste d'abord aux autres
/// fils : la barre doit répondre pendant ce temps.
fn read(index: &RwLock<NameIndex>, root: &Path, seen: &mut Seen) -> Result<(), IndexFull> {
    scan_shared(index, root, READERS, &system::yield_processor, seen)
}

impl Service {
    fn run(self) {
        // L'index de la dernière fois sert tout de suite, le temps de tout relire.
        let file = self.file.as_ref();
        let loaded = file
            .and_then(|file| fs::read(file).ok())
            .and_then(|bytes| NameIndex::load(&bytes).ok())
            .map(|index| self.replace(index))
            .is_some();
        let tx = self.tx.clone();
        // En cas d'échec, les disques branchés plus tard attendront le prochain
        // lancement.
        let _ = volumes::on_change(move || {
            let _ = tx.send(Message::Volumes);
        });
        let mut now = Following {
            watchers: Watchers::new(),
            look_again: None,
            reread: None,
            full_check: None,
            lost: false,
            last: Instant::now(),
            pause: MIN_PAUSE,
            replay: None,
        };
        // Surveiller avant de parcourir : aucun changement ne passe entre les deux.
        self.watch_new(&mut now.watchers);
        if loaded {
            wait_for_service();
        } else {
            self.start_with_the_profile();
        }
        if !loaded || self.catch_up(&now.watchers).is_err() {
            self.rescan(&mut now);
        } else {
            // Le journal ne dit pas qu'un dossier est devenu interdit : ses anciens noms
            // resteraient visibles.
            now.full_check = Some(Instant::now() + FULL_CHECK);
        }
        loop {
            let planned = [now.look_again, now.reread, now.full_check];
            let message = match planned.into_iter().flatten().min() {
                // Attente bloquante : aucun réveil quand le disque ne bouge pas.
                None => self.rx.recv().ok(),
                Some(at) => {
                    let left = at.saturating_duration_since(Instant::now());
                    self.rx.recv_timeout(left).ok()
                }
            };
            if let Some(message) = message {
                self.handle(message, &mut now);
            }
            let due = |at: Option<Instant>| at.is_some_and(|at| at <= Instant::now());
            if due(now.look_again) {
                now.look_again = None;
                self.look_at_drives(&mut now.watchers);
            }
            if due(now.reread) || due(now.full_check) {
                self.rescan(&mut now);
            }
        }
    }

    fn handle(&self, message: Message, now: &mut Following) {
        match message {
            Message::Drive(_, Event::Changes(changes)) => {
                self.waiting
                    .count
                    .fetch_sub(changes.len(), Ordering::SeqCst);
                match &mut now.replay {
                    Some(replay) if replay.len() + changes.len() <= MAX_WAITING => {
                        replay.extend(changes.iter().cloned());
                    }
                    Some(_) => self.lost_changes(now),
                    None => {}
                }
                self.apply(changes);
                // Changerait les identifiants que la relecture en cours utilise.
                if now.replay.is_none() {
                    self.compact();
                }
            }
            Message::Drive(_, Event::Overflow) => {
                self.waiting.dropping.store(false, Ordering::SeqCst);
                self.lost_changes(now);
            }
            Message::Drive(drive, event @ (Event::Lost | Event::Released)) => {
                now.watchers.remove(&drive);
                let wait = match event {
                    Event::Released => EJECTION,
                    _ => SETTLE,
                };
                now.look_again = Some(Instant::now() + wait);
            }
            Message::Volumes => {
                now.look_again
                    .get_or_insert_with(|| Instant::now() + SETTLE);
            }
            Message::Reread => now.reread = Some(Instant::now()),
            Message::Done => {}
        }
    }

    /// Prévoit une relecture. L'index continue de suivre le disque d'ici là.
    fn lost_changes(&self, now: &mut Following) {
        if now.replay.is_some() {
            // Une relecture est en cours : le délai se compte à partir de sa fin.
            now.lost = true;
        } else if now.reread.is_none() {
            now.pause = if now.last.elapsed() < now.pause {
                (now.pause * 2).min(MAX_PAUSE)
            } else {
                MIN_PAUSE
            };
            now.reread = Some(now.last + now.pause);
        }
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, NameIndex> {
        self.index.write().unwrap_or_else(|e| e.into_inner())
    }

    fn replace(&self, index: NameIndex) {
        let old = std::mem::replace(&mut *self.write(), index);
        // Libéré hors du verrou : cela prend du temps sur un gros index.
        drop(old);
    }

    /// Surveille les disques qui ne le sont pas encore, et les renvoie.
    fn watch_new(&self, watchers: &mut Watchers) -> Vec<PathBuf> {
        let mut new = Vec::new();
        for drive in drives::local() {
            if !watchers.contains_key(&drive)
                && let Some(watcher) = self.watch(&drive)
            {
                watchers.insert(drive.clone(), watcher);
                new.push(drive);
            }
        }
        new
    }

    fn watch(&self, drive: &Path) -> Option<Watcher> {
        let (tx, waiting, root) = (self.tx.clone(), self.waiting.clone(), drive.to_owned());
        drives::watch(drive, Watch::Names, move |event| {
            let event = match event {
                Event::Changes(changes) => {
                    let count = waiting.count.load(Ordering::SeqCst) + changes.len();
                    if count > MAX_WAITING {
                        // Une seule demande de relecture, jusqu'à ce qu'elle soit reçue.
                        if waiting.dropping.swap(true, Ordering::SeqCst) {
                            return;
                        }
                        Event::Overflow
                    } else {
                        waiting.count.fetch_add(changes.len(), Ordering::SeqCst);
                        Event::Changes(changes)
                    }
                }
                other => other,
            };
            let _ = tx.send(Message::Drive(root.clone(), event));
        })
        .ok()
    }

    /// Premier lancement : les fichiers de l'utilisateur d'abord, pour qu'ils soient
    /// trouvés sans attendre la lecture de tous les disques.
    fn start_with_the_profile(&self) {
        if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            self.write().expect_many();
            // Index plein : la relecture qui suit gardera ce qui tient.
            let _ = read(&self.index, &profile, &mut Seen::new(&self.index, &profile));
        }
    }

    /// Applique à l'index enregistré ce que le journal NTFS a noté depuis. Échoue
    /// si un seul disque n'a pas pu être rattrapé : tout est alors à relire.
    fn catch_up(&self, watchers: &Watchers) -> io::Result<()> {
        let mut positions = self.load_positions();
        let letters: Vec<u8> = watchers.keys().filter_map(|d| letter(d)).collect();
        if letters.len() != watchers.len()
            || letters.len() != positions.len()
            || !letters.iter().all(|l| positions.contains_key(l))
        {
            return Err(ErrorKind::NotFound.into());
        }
        let mut folders = Vec::new();
        for (&drive, position) in &mut positions {
            let since = *position;
            let mut pipe = service::connect()?;
            Request::Changes { drive, since }.write(&mut pipe)?;
            let (ids, now) = volume::changes(&mut pipe)?;
            let root = Root::open(drive)?;
            // Un dossier supprimé depuis ne s'ouvre plus : son parent est aussi dans
            // la liste, et sa relecture le retirera.
            folders.extend(ids.into_iter().filter_map(|id| root.folder(id).ok()));
            *position = now;
        }
        if !folders.is_empty() {
            self.apply(refresh(&self.index, &folders));
            self.compact();
            self.save(&positions);
        }
        Ok(())
    }

    /// Relit tout sur un autre fil, en continuant à suivre les changements. L'index reste
    /// en service : ce qui est lu est trouvé aussitôt, et ce qui n'a pas été revu n'est
    /// retiré qu'à la fin.
    fn rescan(&self, now: &mut Following) {
        // Les pertes déjà signalées sont couvertes par cette relecture.
        let start = Instant::now();
        while start.elapsed() < SETTLE
            && let Ok(message) = self.rx.try_recv()
        {
            self.handle(message, now);
        }
        now.reread = None;
        now.full_check = None;
        now.replay = Some(Vec::new());
        self.watch_new(&mut now.watchers);
        let drives: Vec<PathBuf> = now.watchers.keys().cloned().collect();
        let read = std::thread::scope(|s| {
            let (tx, index) = (self.tx.clone(), &*self.index);
            let reading = s.spawn(move || {
                // Envoyé même si la lecture plante : l'attente ci-dessous finit toujours.
                let _done = Finally(|| drop(tx.send(Message::Done)));
                read_all(index, &drives)
            });
            loop {
                match self.rx.recv() {
                    Ok(Message::Done) | Err(_) => break,
                    Ok(message) => self.handle(message, now),
                }
            }
            reading.join()
        });
        let replay = now.replay.take().unwrap_or_default();
        now.last = Instant::now();
        if std::mem::take(&mut now.lost) {
            self.lost_changes(now);
        }
        // Lecture interrompue par une erreur interne : rien n'est retiré.
        if let Ok((seen, mut positions)) = read {
            for seen in seen {
                forget_unseen(&self.index, &seen);
            }
            // Un disque présent mais plus suivi garde ses noms. Sans sa position, il sera
            // relu au prochain lancement.
            self.forget_missing(&drives::local());
            let followed: Vec<u8> = now.watchers.keys().filter_map(|d| letter(d)).collect();
            positions.retain(|drive, _| followed.contains(drive));
            self.apply(replayed(replay));
            self.compact();
            self.save(&positions);
        }
    }

    /// Ajoute les disques apparus, retire ceux qui ont disparu.
    fn look_at_drives(&self, watchers: &mut Watchers) {
        let present = drives::local();
        watchers.retain(|drive, _| present.contains(drive));
        self.forget_missing(&present);
        for drive in self.watch_new(watchers) {
            // Retour après une erreur : ce qui était connu sert jusqu'à la fin.
            let mut seen = Seen::new(&self.index, &drive);
            if read(&self.index, &drive, &mut seen).is_ok() {
                forget_unseen(&self.index, &seen);
            }
        }
        self.compact();
    }

    /// Oublie les disques qui ne sont pas dans cette liste.
    fn forget_missing(&self, present: &[PathBuf]) {
        let known = {
            let index = self.index.read().unwrap_or_else(|e| e.into_inner());
            index.roots()
        };
        for root in known {
            let drive = PathBuf::from(format!("{}\\", String::from_utf8_lossy(&root)));
            if !present.contains(&drive) {
                self.apply(vec![Change::Removed(drive)]);
            }
        }
    }

    fn apply(&self, changes: Vec<Change>) {
        let mut removed = Vec::new();
        for change in changes {
            let ready = prepare(change);
            // Verrou pris par changement : une recherche n'attend jamais longtemps.
            // Index plein : ce nom manquera.
            let _ = commit(&mut self.write(), ready, &mut removed);
        }
        forget_orphans(&self.index, &removed);
    }

    /// Rend la place des noms retirés, s'il y en a beaucoup.
    fn compact(&self) {
        let compacted = {
            let index = self.index.read().unwrap_or_else(|e| e.into_inner());
            index.is_fragmented().then(|| index.compact())
        };
        // Seul ce fil modifie l'index en ce moment : rien n'a changé depuis la lecture.
        if let Some(index) = compacted {
            self.replace(index);
        }
    }

    /// Une ligne par disque : lettre, journal, position.
    fn load_positions(&self) -> Positions {
        let file = self.file.as_ref().map(|f| f.with_extension("journal"));
        let text = file.and_then(|f| fs::read_to_string(f).ok());
        let text = text.unwrap_or_default();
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
        let Some(file) = &self.file else { return };
        let known = file.with_extension("journal");
        if let Err(e) = fs::remove_file(&known)
            && e.kind() != ErrorKind::NotFound
        {
            return;
        }
        let temp = file.with_extension("tmp");
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        let written = File::create(&temp).and_then(|f| {
            index.save(BufWriter::new(&f))?;
            f.sync_all()
        });
        drop(index);
        if written.and_then(|()| fs::rename(&temp, file)).is_err() {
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

/// Exécute une action à la destruction.
struct Finally<F: Fn()>(F);

impl<F: Fn()> Drop for Finally<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Liste d'un disque par le service NTFS, s'il est installé.
fn ask_list(index: &RwLock<NameIndex>, drive: u8, seen: &mut Seen) -> io::Result<Position> {
    let mut pipe = service::connect()?;
    Request::List { drive }.write(&mut pipe)?;
    let position = volume::list(index, drive, &mut pipe, seen)?;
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
                read(index, Path::new(dir), seen).map_err(io::Error::other)?;
            }
        }
    }
    Ok(position)
}

/// Lit tous les noms de ces disques. Renvoie ce qui a été revu sur chaque disque lu en
/// entier, et la position du journal de ceux que le service NTFS a listés.
fn read_all(index: &RwLock<NameIndex>, drives: &[PathBuf]) -> (Vec<Seen>, Positions) {
    let mut done = Vec::new();
    let mut positions = Positions::new();
    for drive in drives {
        let mut seen = Seen::new(index, drive);
        if let Some(letter) = letter(drive)
            && let Ok(position) = ask_list(index, letter, &mut seen)
        {
            positions.insert(letter, position);
            done.push(seen);
            continue;
        }
        // Une liste interrompue ne prouve rien.
        let mut seen = Seen::new(index, drive);
        // Index plein (plus de 2 milliards de noms) : on garde ce qui tient.
        if read(index, drive, &mut seen).is_err() {
            break;
        }
        done.push(seen);
    }
    (done, positions)
}

/// Si le service est installé mais n'a pas encore démarré, lui laisse un peu de temps :
/// le journal évite alors de relire tous les disques.
fn wait_for_service() {
    let start = Instant::now();
    while service::is_installed()
        && service::running_pid().is_none()
        && start.elapsed() < SERVICE_START
    {
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Installe ou retire le service NTFS, puis appelle `done`. L'UAC demande l'accord de
/// l'utilisateur : un refus de sa part n'est pas une erreur.
pub fn change_service(program: PathBuf, install: bool, done: impl FnOnce() + Send + 'static) {
    // Une seule demande à la fois, même si les réglages sont enregistrés deux fois.
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let work = move || {
        let changed = Com::init().and_then(|_com| service::change(&program, install));
        ASKING.store(false, Ordering::SeqCst);
        match changed {
            Ok(()) => done(),
            Err(e) if service::was_cancelled(&e) => {}
            Err(e) => shell::show_error(&format!("Volt : {}", e.message())),
        }
    };
    if let Err(e) = std::thread::Builder::new()
        .name("volt-uac".into())
        .spawn(work)
    {
        ASKING.store(false, Ordering::SeqCst);
        shell::show_error(&format!("Volt : {e}"));
    }
}

/// Lance `run` sur un fil qui cède la place à tout le reste.
pub fn background(name: &str, run: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            system::enter_background();
            run();
        })
        .map(|_| ())
}
