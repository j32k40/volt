//! Parcours parallèle d'un disque, et application des changements en direct.

use crate::{Id, IndexFull, NameIndex, SEPARATOR};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex};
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

/// Ajoute à `index` tout ce que contient `root`. `false` si `go_on` a demandé
/// l'arrêt ; l'index est alors incomplet.
pub fn scan(
    index: &mut NameIndex,
    root: &Path,
    threads: usize,
    go_on: &(dyn Fn() -> bool + Sync),
) -> Result<bool, IndexFull> {
    let root_id = insert_path(index, root, true)?;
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
                while let Some((dir, id)) = queue.pop() {
                    let entries = if go_on() { read_dir(&dir) } else { Vec::new() };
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
            for e in entries {
                if result.is_err() {
                    break;
                }
                match index.insert(Some(id), &e.name, e.dir) {
                    Ok(child) if e.dir => below.push((dir.join(from_bytes(&e.name)), child)),
                    Ok(_) => {}
                    Err(full) => result = Err(full),
                }
            }
            queue.push(below);
            queue.done();
        }
        result
    })?;
    Ok(go_on())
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
    Rename(PathBuf, PathBuf),
}

/// Lit ce qu'il faut sur le disque, sans toucher à l'index : aucune recherche
/// n'attend pendant ce temps.
pub fn prepare(change: Change) -> Ready {
    let path = match change {
        Change::Removed(path) => return Ready::Remove(path),
        Change::Renamed(from, to) => return Ready::Rename(from, to),
        Change::Added(path) => path,
    };
    // Déjà disparu : rien à ajouter.
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Ready::Add(Vec::new());
    };
    let mut found = vec![(path, is_real_dir(&meta))];
    // Un dossier déplacé depuis un autre disque arrive déjà rempli.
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
    Ready::Add(found)
}

/// Met l'index à jour, sans accès au disque. Renvoie un changement à préparer à
/// son tour quand l'origine d'un renommage était inconnue.
pub fn commit(index: &mut NameIndex, ready: Ready) -> Result<Option<Change>, IndexFull> {
    let find = |index: &NameIndex, path: &Path| index.find_path(&to_bytes(path.as_os_str()));
    match ready {
        Ready::Add(found) => {
            for (path, dir) in found {
                insert_path(index, &path, dir)?;
            }
        }
        Ready::Remove(path) => {
            if let Some(id) = find(index, &path) {
                index.remove(id);
            }
        }
        Ready::Rename(from, to) => {
            let parent = to.parent().and_then(|p| find(index, p));
            match (find(index, &from), parent, to.file_name()) {
                (Some(id), Some(parent), Some(name)) => {
                    index.rename(id, Some(parent), &to_bytes(name))?;
                }
                _ => return Ok(Some(Change::Added(to))),
            }
        }
    }
    Ok(None)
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
        let mut next = Some(change);
        while let Some(change) = next {
            next = commit(index, prepare(change)).unwrap();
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
        assert_eq!(scan(&mut index, tmp.path(), 4, &|| true), Ok(true));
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
        scan(&mut index, tmp.path(), 4, &|| true).unwrap();
        assert_eq!(index.len(), before);
    }

    #[test]
    fn system_folders_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["$Recycle.Bin", "System Volume Information", "Recettes"] {
            fs::create_dir(tmp.path().join(name)).unwrap();
        }
        let mut index = NameIndex::new();
        scan(&mut index, tmp.path(), 2, &|| true).unwrap();
        assert_eq!(
            (count(&index, "rec"), count(&index, "system volume")),
            (1, 0)
        );
    }

    #[test]
    fn stops_on_request() {
        let (tmp, _) = tree();
        assert_eq!(
            scan(&mut NameIndex::new(), tmp.path(), 4, &|| false),
            Ok(false)
        );
    }

    #[cfg(unix)]
    #[test]
    fn link_loops_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(tmp.path(), tmp.path().join("boucle")).unwrap();
        let mut index = NameIndex::new();
        scan(&mut index, tmp.path(), 2, &|| true).unwrap();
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
}
