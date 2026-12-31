//! Réponses aux clients, filtrées selon leurs droits.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use volt_core::usn::{REASON_CREATE, REASON_DELETE, REASON_RENAME_NEW, REASON_RENAME_OLD, Record};
use volt_core::volume::{Moved, Node, Position, Reply, Request, send_batched};
use volt_core::wtf8;
use volt_platform_windows::ntfs::{Volume, is_listable};
use volt_platform_windows::pipe::{MAX_CLIENTS, Pipe};

/// Au-delà, relire la liste complète va plus vite.
const MAX_CHANGES: usize = 100_000;
/// NTFS réserve les premiers numéros à ses propres fichiers ($MFT, $Extend…).
const FIRST_USER_RECORD: u64 = 24;

/// Même nom que le service : voir `volt_platform_windows::service::NAME`.
const PIPE: &str = volt_platform_windows::service::NAME;

pub fn serve() {
    // Le tout premier canal doit être le nôtre. Sinon, un autre programme a pris ce
    // nom : mieux vaut s'arrêter que de partager.
    let Ok(first) = Pipe::listen(PIPE, true) else {
        return;
    };
    let workers: Vec<_> = (1..MAX_CLIENTS)
        .map(|_| std::thread::spawn(|| work(None)))
        .collect();
    work(Some(first));
    for worker in workers {
        let _ = worker.join();
    }
}

fn work(mut ready: Option<Pipe>) {
    loop {
        let pipe = ready.take().map_or_else(|| Pipe::listen(PIPE, false), Ok);
        let Ok(mut pipe) = pipe else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        if pipe.accept().is_ok() {
            // Un client fautif ou parti : sa connexion se ferme, rien de plus.
            let _ = answer(&mut pipe);
        }
    }
}

fn answer(pipe: &mut Pipe) -> io::Result<()> {
    let request = Request::read(pipe)?;
    let done = match request {
        Request::List { drive } => list(pipe, drive),
        Request::Changes { drive, since } => changes(pipe, drive, since),
    };
    // Une seule réponse pour tous les échecs : elle ne dit pas pourquoi.
    if done? {
        Ok(())
    } else {
        Reply::Unavailable.write(pipe)
    }
}

fn list(pipe: &mut Pipe, drive: u8) -> io::Result<bool> {
    let Ok((volume, position)) = Volume::open(drive) else {
        return Ok(false);
    };
    let Ok(records) = volume.list() else {
        return Ok(false);
    };
    let nodes = {
        let Ok(_client) = pipe.impersonate() else {
            return Ok(false);
        };
        visible(records, volume.root_id, &|id| {
            volume.open_listable(id).is_ok()
        })
    };
    Reply::Root(volume.root_id).write(pipe)?;
    send_batched(pipe, nodes, |n| n.name.len(), Reply::Nodes)?;
    Reply::End(position).write(pipe)?;
    Ok(true)
}

/// Descend depuis la racine en ne traversant que les dossiers que le client peut
/// lister. Un nom situé sous un dossier interdit n'est jamais atteint.
fn visible(records: Vec<Record>, root: u64, listable: &dyn Fn(u64) -> bool) -> Vec<Node> {
    let mut children: HashMap<u64, Vec<Record>> = HashMap::new();
    for r in records {
        // La racine est son propre parent.
        if r.id != r.parent {
            children.entry(r.parent).or_default().push(r);
        }
    }
    let mut out = Vec::new();
    let mut pending = vec![root];
    while let Some(dir) = pending.pop() {
        // Retiré de la table : une boucle de parents ne peut pas se répéter.
        let Some(inside) = children.remove(&dir) else {
            continue;
        };
        if !listable(dir) {
            continue;
        }
        for r in inside {
            // Les 48 bits bas sont le numéro, le reste un compteur de réemploi.
            if r.id & 0xFFFF_FFFF_FFFF < FIRST_USER_RECORD {
                continue;
            }
            if r.dir {
                pending.push(r.id);
            }
            out.push(Node {
                id: r.id,
                parent: dir,
                dir: r.dir,
                name: wtf8::from_wide(&r.name),
            });
        }
    }
    out
}

fn changes(pipe: &mut Pipe, drive: u8, since: Position) -> io::Result<bool> {
    let Ok((volume, now)) = Volume::open(drive) else {
        return Ok(false);
    };
    if since.journal != now.journal || since.next > now.next {
        return Ok(false);
    }
    let Ok((records, next)) = volume.changes(since) else {
        return Ok(false);
    };
    // Après le renommage d'un dossier, les chemins actuels ne correspondent plus à
    // ceux du moment : le client redemande alors la liste complète.
    let renamed = REASON_RENAME_OLD | REASON_RENAME_NEW;
    if records.len() > MAX_CHANGES || records.iter().any(|r| r.dir && r.reason & renamed != 0) {
        return Ok(false);
    }
    let moved = {
        let Ok(_client) = pipe.impersonate() else {
            return Ok(false);
        };
        let mut folders = Folders {
            volume: &volume,
            paths: HashMap::new(),
            listable: HashMap::new(),
        };
        records
            .iter()
            .filter_map(|r| folders.change(r))
            .collect::<Vec<_>>()
    };
    let size = |m: &Moved| match m {
        Moved::Added(p) | Moved::Removed(p) => p.len(),
    };
    send_batched(pipe, moved, size, Reply::Moved)?;
    Reply::End(Position {
        journal: now.journal,
        next,
    })
    .write(pipe)?;
    Ok(true)
}

/// « \\\\?\\ », préfixe des chemins sans limite de longueur.
const VERBATIM: [u16; 4] = [92, 92, 63, 92];

/// À n'utiliser que sous l'identité du client.
struct Folders<'a> {
    volume: &'a Volume,
    paths: HashMap<u64, Option<PathBuf>>,
    listable: HashMap<PathBuf, bool>,
}

impl Folders<'_> {
    fn change(&mut self, r: &Record) -> Option<Moved> {
        let volume = self.volume;
        let parent = self
            .paths
            .entry(r.parent)
            .or_insert_with(|| volume.open_listable(r.parent).ok()?.path().ok())
            .clone()?;
        if !self.all_listable(&parent) {
            return None;
        }
        let path = parent.join(OsString::from_wide(&r.name));
        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        let path = wtf8::from_wide(wide.strip_prefix(&VERBATIM).unwrap_or(&wide));
        // Un même enregistrement peut cumuler création et suppression.
        if r.reason & (REASON_DELETE | REASON_RENAME_OLD) != 0 {
            Some(Moved::Removed(path))
        } else if r.reason & (REASON_CREATE | REASON_RENAME_NEW) != 0 {
            Some(Moved::Added(path))
        } else {
            None
        }
    }

    /// Tous les dossiers jusqu'à la racine doivent être visibles, comme pour `list`.
    fn all_listable(&mut self, dir: &Path) -> bool {
        dir.ancestors().all(|d| {
            *self
                .listable
                .entry(d.to_owned())
                .or_insert_with(|| is_listable(d))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u64, parent: u64, dir: bool, name: &str) -> Record {
        Record {
            id,
            parent,
            reason: 0,
            dir,
            name: name.encode_utf16().collect(),
        }
    }

    #[test]
    fn nothing_leaks_below_a_forbidden_folder() {
        let records = vec![
            record(5, 5, true, "."),
            record(0, 5, false, "$MFT"),
            record(11, 5, true, "$Extend"),
            record(30, 11, false, "$Quota"),
            record(31, 5, true, "Users"),
            record(32, 31, true, "alice"),
            record(33, 32, false, "secret.txt"),
            record(34, 32, true, "public"),
            record(35, 34, false, "dessous.txt"),
            record(36, 31, false, "desktop.ini"),
            record(37, 5, true, "$WinREAgent"),
            // Boucle et orphelin : jamais atteints.
            record(38, 39, true, "a"),
            record(39, 38, true, "b"),
            record(40, 99, false, "c"),
        ];
        let nodes = visible(records, 5, &|id| id != 32);
        let mut names: Vec<_> = nodes
            .iter()
            .map(|n| String::from_utf8_lossy(&n.name))
            .collect();
        names.sort();
        // Le dossier interdit est lui-même visible, comme dans l'Explorateur.
        assert_eq!(names, ["$WinREAgent", "Users", "alice", "desktop.ini"]);
    }
}
