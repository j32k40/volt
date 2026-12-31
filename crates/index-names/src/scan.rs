//! Parcours parallèle d'un disque, et application des changements en direct.

use crate::{Id, IndexFull, NameIndex, SEPARATOR};
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use volt_core::files::Change;

struct Entry {
    name: Vec<u8>,
    dir: bool,
}

/// Dossiers restant à lire. Le parcours est fini quand la file est vide et
/// qu'aucun dossier n'est en cours de traitement.
struct Queue {
    todo: Mutex<Vec<(PathBuf, Id)>>,
    ready: Condvar,
    open: AtomicUsize,
}

impl Queue {
    fn push(&self, dirs: Vec<(PathBuf, Id)>) {
        self.open.fetch_add(dirs.len(), Ordering::SeqCst);
        self.lock().extend(dirs);
        self.ready.notify_all();
    }

    fn done(&self) {
        if self.open.fetch_sub(1, Ordering::SeqCst) == 1 {
            // Le verrou évite de réveiller un fil juste avant qu'il ne s'endorme.
            let _guard = self.lock();
            self.ready.notify_all();
        }
    }

    fn pop(&self) -> Option<(PathBuf, Id)> {
        let mut todo = self.lock();
        loop {
            if let Some(next) = todo.pop() {
                return Some(next);
            }
            if self.open.load(Ordering::SeqCst) == 0 {
                return None;
            }
            todo = self.ready.wait(todo).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(PathBuf, Id)>> {
        self.todo.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Entrées revues pendant la relecture d'un disque, parmi celles qu'il avait au début.
pub struct Seen {
    bits: Vec<u64>,
    known: usize,
}

impl Seen {
    pub fn new(index: &RwLock<NameIndex>, drive: &Path) -> Self {
        let index = read_lock(index);
        let known = index.entry_parent.len();
        let mut seen = Self {
            bits: vec![0; known.div_ceil(64)],
            known,
        };
        let drive = index.find_path(&to_bytes(drive.as_os_str()));
        for id in 0..known as Id {
            // Le reste n'est pas concerné : il compte comme déjà revu.
            if !drive.is_some_and(|drive| index.is_inside(id, drive)) {
                seen.mark(id);
            }
        }
        seen
    }

    pub(crate) fn mark(&mut self, id: Id) {
        // Une entrée ajoutée depuis le début n'est jamais périmée.
        if let Some(bits) = self.bits.get_mut(id as usize / 64) {
            *bits |= 1 << (id % 64);
        }
    }

    fn has(&self, id: Id) -> bool {
        self.bits[id as usize / 64] & (1 << (id % 64)) != 0
    }
}

/// Entrées ajoutées, ou retirées, en tenant une fois le verrou : une recherche ne
/// l'attend jamais longtemps.
pub(crate) const LOT: usize = 2_000;

pub(crate) fn read_lock(index: &RwLock<NameIndex>) -> RwLockReadGuard<'_, NameIndex> {
    index.read().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn write_lock(index: &RwLock<NameIndex>) -> RwLockWriteGuard<'_, NameIndex> {
    index.write().unwrap_or_else(|e| e.into_inner())
}

/// Ajoute à `index` tout ce que contient `root`. Voir `scan_shared`.
pub fn scan(
    index: &mut NameIndex,
    root: &Path,
    threads: usize,
    on_start: &(dyn Fn() + Sync),
) -> Result<(), IndexFull> {
    let shared = RwLock::new(std::mem::take(index));
    let mut seen = Seen::new(&shared, root);
    let done = scan_shared(&shared, root, threads, on_start, &mut seen);
    *index = shared.into_inner().unwrap_or_else(|e| e.into_inner());
    done
}

/// Ajoute à `index`, qui reste utilisable pendant ce temps, tout ce que contient `root`,
/// et note dans `seen` ce qui y était déjà. Chaque fil de lecture appelle d'abord
/// `on_start`, par exemple pour baisser sa priorité.
///
/// `index` peut être modifié par ailleurs, sauf par `compact`, qui change les
/// identifiants.
pub fn scan_shared(
    index: &RwLock<NameIndex>,
    root: &Path,
    threads: usize,
    on_start: &(dyn Fn() + Sync),
    seen: &mut Seen,
) -> Result<(), IndexFull> {
    let root_id = {
        let mut index = write_lock(index);
        let id = insert_path(&mut index, root, true)?;
        let mut at = Some(id);
        while let Some(id) = at {
            seen.mark(id);
            at = index.parent(id);
        }
        id
    };
    let queue = Queue {
        todo: Mutex::default(),
        ready: Condvar::new(),
        open: AtomicUsize::new(0),
    };
    queue.push(vec![(root.to_owned(), root_id)]);
    // Borné : si l'insertion prend du retard, la lecture ralentit au lieu de
    // remplir la mémoire.
    let (tx, rx) = mpsc::sync_channel::<(PathBuf, Id, Vec<Entry>)>(256);
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            let (tx, queue) = (tx.clone(), &queue);
            s.spawn(move || {
                on_start();
                while let Some((dir, id)) = queue.pop() {
                    let entries = read_dir(&dir);
                    // Le dossier reste « en cours » jusqu'à son insertion.
                    if tx.send((dir, id, entries)).is_err() {
                        queue.done();
                    }
                }
            });
        }
        drop(tx);
        let mut result = Ok(());
        for (dir, id, entries) in rx {
            let mut below = Vec::new();
            for lot in entries.chunks(LOT) {
                let mut index = write_lock(index);
                // Dossier retiré depuis sa lecture.
                if result.is_err() || !index.exists(id) {
                    break;
                }
                for e in lot {
                    match index.insert(Some(id), &e.name, e.dir) {
                        Ok(child) => {
                            seen.mark(child);
                            if e.dir {
                                below.push((dir.join(from_bytes(&e.name)), child));
                            }
                        }
                        Err(full) => {
                            result = Err(full);
                            break;
                        }
                    }
                }
            }
            queue.push(below);
            queue.done();
        }
        result
    })
}

/// Retire ce qui existait avant la relecture et n'a pas été revu.
pub fn forget_unseen(index: &RwLock<NameIndex>, seen: &Seen) {
    let mut removed = Vec::new();
    for from in (0..seen.known).step_by(64 * 1024) {
        let to = (from + 64 * 1024).min(seen.known);
        let lot: Vec<Id> = {
            let index = read_lock(index);
            let ids = from as Id..to as Id;
            ids.filter(|id| !seen.has(*id) && index.exists(*id))
                .collect()
        };
        remove_all(index, &lot);
        removed.extend(lot);
    }
    forget_orphans(index, &removed);
}

/// Retire ce que contenaient ces entrées déjà retirées.
pub fn forget_orphans(index: &RwLock<NameIndex>, removed: &[Id]) {
    if removed.is_empty() {
        return;
    }
    // Une entrée orpheline le reste : la liste est encore juste une fois le verrou rendu.
    let orphans = read_lock(index).orphans(removed);
    remove_all(index, &orphans);
}

/// Retire tout ce qui a été ajouté depuis que l'index avait `known` identifiants.
pub(crate) fn forget_since(index: &RwLock<NameIndex>, known: usize) {
    let added: Vec<Id> = {
        let index = read_lock(index);
        let ids = known as Id..index.entry_parent.len() as Id;
        ids.filter(|id| index.exists(*id)).collect()
    };
    remove_all(index, &added);
    forget_orphans(index, &added);
}

fn remove_all(index: &RwLock<NameIndex>, ids: &[Id]) {
    for lot in ids.chunks(LOT) {
        let mut index = write_lock(index);
        for id in lot {
            index.remove(*id);
        }
    }
}

fn read_dir(dir: &Path) -> Vec<Entry> {
    // Un dossier interdit ou disparu est simplement vide.
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| !is_system_folder(e.file_name().as_encoded_bytes()))
        .filter_map(|e| {
            // Sous Windows, ces informations viennent du listage : aucun accès de plus.
            let meta = e.metadata().ok()?;
            Some(Entry {
                name: to_bytes(e.file_name().as_os_str()),
                dir: is_real_dir(&meta),
            })
        })
        .collect()
}

/// Corbeille et points de restauration : jamais utiles, souvent interdits.
pub(crate) fn is_system_folder(name: &[u8]) -> bool {
    ["$RECYCLE.BIN", "System Volume Information"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n.as_bytes()))
}

/// Une jonction ou un lien est un nom à trouver, jamais un dossier à suivre : pas
/// de boucle, pas de doublon.
fn is_real_dir(meta: &Metadata) -> bool {
    meta.is_dir() && !meta.is_symlink()
}

/// Changement dont tout ce qui demande le disque a déjà été lu.
#[derive(Debug)]
pub enum Ready {
    Add(Vec<(PathBuf, bool)>),
    Remove(PathBuf),
    /// Origine, destination, et ce que contient maintenant celle-ci.
    Rename(PathBuf, PathBuf, Vec<(PathBuf, bool)>),
}

/// Vrai pour la corbeille, les points de restauration, et tout ce qu'ils contiennent.
fn is_in_system_folder(path: &Path) -> bool {
    path.iter()
        .any(|part| is_system_folder(part.as_encoded_bytes()))
}

/// `path` et tout ce qu'il contient. Vide s'il a disparu ou n'est pas à indexer.
fn read_tree(path: PathBuf) -> Vec<(PathBuf, bool)> {
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Vec::new();
    };
    if is_in_system_folder(&path) {
        return Vec::new();
    }
    let mut found = vec![(path, is_real_dir(&meta))];
    let mut next = 0;
    while let Some((path, dir)) = found.get(next).cloned() {
        if dir {
            let below = read_dir(&path);
            found.extend(
                below
                    .into_iter()
                    .map(|e| (path.join(from_bytes(&e.name)), e.dir)),
            );
        }
        next += 1;
    }
    found
}

/// Lit ce qu'il faut sur le disque, sans toucher à l'index : aucune recherche
/// n'attend pendant ce temps.
pub fn prepare(change: Change) -> Ready {
    match change {
        Change::Removed(path) => Ready::Remove(path),
        Change::Modified(_) => Ready::Add(Vec::new()),
        // Un dossier déplacé depuis un autre disque arrive déjà rempli.
        Change::Added(path) => Ready::Add(read_tree(path)),
        // Un fichier créé dans un dossier juste avant que celui-ci soit renommé n'a
        // pas pu être lu sous l'ancien nom : le contenu est donc relu.
        Change::Renamed(from, to) => {
            let found = read_tree(to.clone());
            Ready::Rename(from, to, found)
        }
    }
}

/// Changements déjà appliqués une fois, à refaire après une relecture. Un renommage ne peut
/// pas être refait tel quel : l'ancien nom a pu être repris entre-temps par un autre dossier,
/// comme quand un programme se met à jour. L'état du disque aux deux endroits fait foi.
pub fn replayed(changes: Vec<Change>) -> Vec<Change> {
    let again = |change| match change {
        Change::Renamed(from, to) => vec![
            Change::Removed(from.clone()),
            Change::Removed(to.clone()),
            Change::Added(from),
            Change::Added(to),
        ],
        other => vec![other],
    };
    changes.into_iter().flat_map(again).collect()
}

/// Met l'index à jour, sans accès au disque. Ajoute à `removed` les entrées retirées, dont
/// le contenu reste à oublier : voir `forget_orphans`.
pub fn commit(index: &mut NameIndex, ready: Ready, removed: &mut Vec<Id>) -> Result<(), IndexFull> {
    let find = |index: &NameIndex, path: &Path| index.find_path(&to_bytes(path.as_os_str()));
    let found = match ready {
        Ready::Add(found) => found,
        Ready::Remove(path) => {
            if let Some(id) = find(index, &path) {
                index.remove(id);
                removed.push(id);
            }
            return Ok(());
        }
        Ready::Rename(from, to, found) => {
            let parent = to.parent().and_then(|p| find(index, p));
            match (find(index, &from), parent, to.file_name()) {
                (Some(id), Some(parent), Some(name)) if !found.is_empty() => {
                    let name = to_bytes(name);
                    // Remplacé par ce nouveau venu.
                    removed.extend(index.find(Some(parent), &name).filter(|old| *old != id));
                    index.rename(id, Some(parent), &name)?;
                }
                // Parti là où l'index ne va pas, comme la corbeille ou un dossier interdit.
                (Some(id), ..) => {
                    index.remove(id);
                    removed.push(id);
                }
                (None, ..) => {}
            }
            found
        }
    };
    for (path, dir) in found {
        insert_path(index, &path, dir)?;
    }
    Ok(())
}

/// Compare ces dossiers au disque, sans descendre dans leurs sous-dossiers : ceux
/// qui sont nouveaux seront lus en entier en appliquant le changement.
pub fn refresh(index: &std::sync::RwLock<NameIndex>, dirs: &[PathBuf]) -> Vec<Change> {
    let paths: Vec<_> = dirs.iter().map(|d| to_bytes(d.as_os_str())).collect();
    let paths: Vec<&[u8]> = paths.iter().map(Vec::as_slice).collect();
    // Le verrou n'est tenu que pour cette copie, jamais pendant un accès au disque.
    let known = {
        let index = index.read().unwrap_or_else(|e| e.into_inner());
        index.contents(&paths)
    };
    let mut out = Vec::new();
    for (dir, mut known) in known {
        let dir: PathBuf = from_bytes(&dir).into();
        match fs::read_dir(&dir) {
            Ok(_) => {}
            // Devenu interdit : ses noms ne doivent plus être montrés.
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {}
            // Disparu entre-temps : son dossier parent le dira.
            Err(_) => continue,
        }
        let mut added = Vec::new();
        for e in read_dir(&dir) {
            if known.get(&e.name) == Some(&e.dir) {
                known.remove(&e.name);
            } else {
                added.push(Change::Added(dir.join(from_bytes(&e.name))));
            }
        }
        // Les retraits d'abord : un fichier a pu être remplacé par un dossier.
        let gone = known.into_keys();
        out.extend(gone.map(|name| Change::Removed(dir.join(from_bytes(&name)))));
        out.extend(added);
    }
    out
}

fn insert_path(index: &mut NameIndex, path: &Path, dir: bool) -> Result<Id, IndexFull> {
    let bytes = to_bytes(path.as_os_str());
    let mut parts = bytes
        .split(|b| *b == SEPARATOR)
        .filter(|p| !p.is_empty())
        .peekable();
    let mut at = None;
    while let Some(part) = parts.next() {
        at = Some(index.insert(at, part, dir || parts.peek().is_some())?);
    }
    at.ok_or(IndexFull)
}

#[cfg(windows)]
pub fn to_bytes(name: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    volt_core::wtf8::from_wide(&name.encode_wide().collect::<Vec<_>>())
}

#[cfg(windows)]
pub fn from_bytes(name: &[u8]) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    // L'index ne contient que du WTF-8 produit par `to_bytes`.
    std::ffi::OsString::from_wide(&volt_core::wtf8::to_wide(name).unwrap_or_default())
}

#[cfg(not(windows))]
pub fn to_bytes(name: &std::ffi::OsStr) -> Vec<u8> {
    name.as_encoded_bytes().to_vec()
}

#[cfg(not(windows))]
pub fn from_bytes(name: &[u8]) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(name.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(index: &mut NameIndex, change: Change) {
        let mut removed = Vec::new();
        commit(index, prepare(change), &mut removed).unwrap();
        for orphan in index.orphans(&removed) {
            index.remove(orphan);
        }
    }

    fn count(index: &NameIndex, q: &str) -> usize {
        index.search(q, 10_000, &|| false).unwrap().len()
    }

    fn tree() -> (tempfile::TempDir, NameIndex) {
        let tmp = tempfile::tempdir().unwrap();
        for d in 0..30 {
            let dir = tmp.path().join(format!("dossier{d}/interne"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..20 {
                fs::write(dir.join(format!("fiche{f}.txt")), "").unwrap();
            }
        }
        let mut index = NameIndex::new();
        assert_eq!(scan(&mut index, tmp.path(), 4, &|| ()), Ok(()));
        (tmp, index)
    }

    #[test]
    fn finds_everything_once() {
        let (tmp, mut index) = tree();
        assert_eq!(
            (count(&index, "fiche"), count(&index, "dossier")),
            (600, 30)
        );
        let before = index.len();
        scan(&mut index, tmp.path(), 4, &|| ()).unwrap();
        assert_eq!(index.len(), before);
    }

    #[test]
    fn system_folders_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["$Recycle.Bin", "System Volume Information", "Recettes"] {
            fs::create_dir(tmp.path().join(name)).unwrap();
        }
        let mut index = NameIndex::new();
        scan(&mut index, tmp.path(), 2, &|| ()).unwrap();
        assert_eq!(
            (count(&index, "rec"), count(&index, "system volume")),
            (1, 0)
        );
    }

    #[cfg(unix)]
    #[test]
    fn link_loops_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("boucle")).unwrap();
        let mut index = NameIndex::new();
        scan(&mut index, tmp.path(), 2, &|| ()).unwrap();
        assert_eq!(count(&index, "boucle"), 1);
    }

    #[test]
    fn live_changes() {
        let (tmp, mut index) = tree();
        // Avec les séparateurs du système, comme les donne Windows.
        let at = |p: &str| tmp.path().join(p.split('/').collect::<PathBuf>());
        fs::write(at("dossier1/neuf.md"), "").unwrap();
        apply(&mut index, Change::Added(at("dossier1/neuf.md")));
        assert_eq!(count(&index, "neuf"), 1);

        fs::rename(at("dossier1"), at("archive")).unwrap();
        apply(&mut index, Change::Renamed(at("dossier1"), at("archive")));
        let hit = index.search("neuf", 1, &|| false).unwrap()[0];
        assert_eq!(
            Path::new("/").join(from_bytes(&index.path(hit.id).unwrap())),
            at("archive/neuf.md")
        );

        apply(&mut index, Change::Removed(at("archive")));
        assert_eq!((count(&index, "neuf"), count(&index, "fiche")), (0, 580));

        // Un dossier plein apparaît d'un coup.
        apply(&mut index, Change::Added(at("archive")));
        assert_eq!((count(&index, "neuf"), count(&index, "fiche")), (1, 600));

        // Renommage dont l'origine n'est pas connue.
        fs::rename(at("archive"), at("retour")).unwrap();
        apply(&mut index, Change::Renamed(at("jamais-vu"), at("retour")));
        assert_eq!(count(&index, "retour"), 1);

        // Créé puis supprimé avant d'être traité.
        apply(&mut index, Change::Added(at("fantome")));
        assert_eq!(count(&index, "fantome"), 0);
    }

    #[test]
    fn files_created_just_before_a_folder_is_renamed_are_found() {
        let (tmp, mut index) = tree();
        let at = |p: &str| tmp.path().join(p.split('/').collect::<PathBuf>());
        fs::write(at("dossier1/tardif.md"), "").unwrap();
        fs::rename(at("dossier1"), at("final")).unwrap();
        // Volt est en retard : le fichier n'est déjà plus sous son premier nom.
        apply(&mut index, Change::Added(at("dossier1/tardif.md")));
        apply(&mut index, Change::Renamed(at("dossier1"), at("final")));
        assert_eq!(count(&index, "tardif"), 1);
        assert_eq!(count(&index, "fiche"), 600);
    }

    /// Tous les chemins, triés, et leur nombre selon l'index.
    fn all(index: &NameIndex) -> (Vec<Vec<u8>>, usize) {
        let ids = 0..index.entry_parent.len() as Id;
        let mut paths: Vec<_> = ids.filter_map(|id| index.path(id)).collect();
        paths.sort();
        (paths, index.len())
    }

    #[test]
    fn reading_again_in_place_gives_the_same_as_a_new_index() {
        let (tmp, index) = tree();
        let at = |p: &str| tmp.path().join(p);
        fs::remove_dir_all(at("dossier1")).unwrap();
        fs::remove_file(at("dossier2/interne/fiche0.txt")).unwrap();
        fs::rename(at("dossier3"), at("dossier4/deplace")).unwrap();
        fs::create_dir(at("dossier1")).unwrap();
        fs::write(at("dossier1/nouveau.txt"), "").unwrap();
        // Un fichier remplacé par un dossier de même nom.
        fs::remove_file(at("dossier5/interne/fiche1.txt")).unwrap();
        fs::create_dir(at("dossier5/interne/fiche1.txt")).unwrap();
        fs::write(at("dossier5/interne/fiche1.txt/dedans.txt"), "").unwrap();

        let shared = RwLock::new(index);
        let mut seen = Seen::new(&shared, tmp.path());
        scan_shared(&shared, tmp.path(), 4, &|| (), &mut seen).unwrap();
        // Rien n'est perdu avant la fin : l'ancien contenu sert encore.
        assert!(count(&shared.read().unwrap(), "fiche0") > 28);
        forget_unseen(&shared, &seen);

        let mut fresh = NameIndex::new();
        scan(&mut fresh, tmp.path(), 4, &|| ()).unwrap();
        assert_eq!(all(&shared.read().unwrap()), all(&fresh));
    }

    #[test]
    fn changes_during_a_reading_are_kept() {
        let (tmp, index) = tree();
        let shared = RwLock::new(index);
        let mut seen = Seen::new(&shared, tmp.path());
        // Chaque changement est appliqué en direct pendant la lecture, puis rejoué à la
        // fin, comme dans l'appli.
        let (tx, rx) = mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| {
                let tx = tx;
                for n in 0..30 {
                    let dir = tmp.path().join(format!("dossier{n}"));
                    let to = tmp
                        .path()
                        .join(format!("dossier{}", (n + 7) % 30))
                        .join(format!("range{n}"));
                    let change = match n % 3 {
                        0 => {
                            fs::write(dir.join("ajout.txt"), "").unwrap();
                            Change::Added(dir.join("ajout.txt"))
                        }
                        1 => {
                            fs::remove_dir_all(dir.join("interne")).unwrap();
                            Change::Removed(dir.join("interne"))
                        }
                        _ => {
                            fs::rename(dir.join("interne"), &to).unwrap();
                            Change::Renamed(dir.join("interne"), to)
                        }
                    };
                    apply(&mut shared.write().unwrap(), change.clone());
                    tx.send(change).unwrap();
                }
            });
            scan_shared(&shared, tmp.path(), 4, &|| (), &mut seen).unwrap();
        });
        forget_unseen(&shared, &seen);
        for change in replayed(rx.into_iter().collect()) {
            apply(&mut shared.write().unwrap(), change);
        }
        let mut fresh = NameIndex::new();
        scan(&mut fresh, tmp.path(), 4, &|| ()).unwrap();
        assert_eq!(all(&shared.read().unwrap()), all(&fresh));
    }

    #[test]
    fn a_replaced_folder_is_not_mixed_with_the_old_one() {
        let tmp = tempfile::tempdir().unwrap();
        let at = |name: &str| tmp.path().join(name);
        for (dir, file) in [("app", "ancien.txt"), ("app.new", "nouveau.txt")] {
            fs::create_dir(at(dir)).unwrap();
            fs::write(at(dir).join(file), "").unwrap();
        }
        let mut index = NameIndex::new();
        scan(&mut index, tmp.path(), 4, &|| ()).unwrap();
        let mut changes = Vec::new();
        for (from, to) in [("app", "app.old"), ("app.new", "app")] {
            fs::rename(at(from), at(to)).unwrap();
            let change = Change::Renamed(at(from), at(to));
            apply(&mut index, change.clone());
            changes.push(change);
        }
        for change in replayed(changes) {
            apply(&mut index, change);
        }
        let mut fresh = NameIndex::new();
        scan(&mut fresh, tmp.path(), 4, &|| ()).unwrap();
        assert_eq!(all(&index), all(&fresh));
    }

    #[test]
    #[cfg(unix)]
    fn names_in_a_folder_now_forbidden_are_not_shown() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, mut index) = tree();
        let dir = tmp.path().join("dossier3/interne");
        let allow = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        let (from, to) = (dir.join("fiche0.txt"), dir.join("licenciement.txt"));
        fs::rename(&from, &to).unwrap();
        allow(0o000);
        // L'administrateur, lui, lit tout : l'essai n'aurait pas de sens.
        if fs::read_dir(&dir).is_err() {
            apply(&mut index, Change::Renamed(from, to));
            assert_eq!(count(&index, "licenciement"), 0);
            let index = std::sync::RwLock::new(index);
            let gone = refresh(&index, std::slice::from_ref(&dir));
            assert_eq!(gone.len(), 19);
            assert!(gone.iter().all(|c| matches!(c, Change::Removed(_))));
        }
        allow(0o755);
    }

    #[test]
    fn deleted_files_do_not_come_back_from_the_recycle_bin() {
        let (tmp, mut index) = tree();
        let at = |p: &str| tmp.path().join(p.split('/').collect::<PathBuf>());
        let bin = at("$Recycle.Bin/S-1-5-21");
        fs::create_dir_all(&bin).unwrap();
        fs::rename(at("dossier1"), bin.join("$RABC123")).unwrap();
        fs::rename(at("dossier2"), bin.join("$RDEF456")).unwrap();
        // Selon Windows, un départ puis une arrivée, ou un renommage.
        apply(&mut index, Change::Removed(at("dossier1")));
        apply(&mut index, Change::Added(bin.join("$RABC123")));
        apply(
            &mut index,
            Change::Renamed(at("dossier2"), bin.join("$RDEF456")),
        );
        assert_eq!(count(&index, "$R"), 0);
        assert_eq!(count(&index, "fiche"), 560);
        // Rien n'est gardé en mémoire : ni les deux dossiers, ni leurs 40 fichiers.
        let mut fresh = NameIndex::new();
        scan(&mut fresh, tmp.path(), 2, &|| ()).unwrap();
        assert_eq!(index.len(), fresh.len());
    }

    #[test]
    fn refresh_finds_what_changed_in_a_folder() {
        let (tmp, index) = tree();
        let at = |p: &str| tmp.path().join(p.split('/').collect::<PathBuf>());
        fs::create_dir_all(at("dossier1/plein/dedans")).unwrap();
        fs::write(at("dossier1/plein/dedans/profond.txt"), "").unwrap();
        fs::rename(at("dossier2"), at("dossier3/deplace")).unwrap();
        let shared = std::sync::RwLock::new(index);
        // « inconnu » et « dossier2 » n'existent pas ou plus : rien à en dire.
        let dirs = [".", "dossier1", "dossier2", "dossier3", "inconnu"].map(|d| match d {
            "." => tmp.path().to_owned(),
            d => at(d),
        });
        let changes = refresh(&shared, &dirs);
        assert_eq!(changes.len(), 3, "{changes:?}");
        let mut index = shared.into_inner().unwrap();
        for change in changes {
            apply(&mut index, change);
        }
        assert_eq!((count(&index, "profond"), count(&index, "deplace")), (1, 1));
        assert_eq!(count(&index, "fiche"), 600);
        let shared = std::sync::RwLock::new(index);
        assert!(refresh(&shared, &dirs).is_empty());
    }
}
