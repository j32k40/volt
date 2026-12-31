//! Réponses aux clients, filtrées selon leurs droits.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use volt_core::usn::Record;
use volt_core::volume::{Node, Position, Reply, Request, send_batched};
use volt_core::wtf8;
use volt_platform_windows::ntfs::Volume;
use volt_platform_windows::pipe::{MAX_CLIENTS, Pipe};

/// Au-delà, relire la liste complète va plus vite.
const MAX_FOLDERS: usize = 100_000;
/// Durée maximale d'une connexion, attente de son tour comprise.
const MAX_CONNECTION: Duration = Duration::from_secs(300);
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

/// Chaque instance du canal sert toute la vie du service : son nom n'est jamais libre.
fn work(ready: Option<Pipe>) {
    let mut pipe = ready.unwrap_or_else(|| {
        loop {
            match Pipe::listen(PIPE, false) {
                Ok(pipe) => return pipe,
                Err(_) => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    });
    loop {
        if pipe.accept().is_ok() {
            // Un client fautif ou parti : sa connexion se ferme, rien de plus.
            let _ = answer(&mut pipe);
        } else {
            std::thread::sleep(Duration::from_millis(100));
        }
        pipe.next_client();
    }
}

/// Un seul disque est lu à la fois : la liste d'un grand disque prend de la place.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static READING: Mutex<()> = Mutex::new(());
    READING.lock().unwrap_or_else(|e| e.into_inner())
}

fn answer(pipe: &mut Pipe) -> io::Result<()> {
    pipe.finish_within(MAX_CONNECTION);
    let request = Request::read(pipe)?;
    let _turn = one_at_a_time();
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
    let mut listing = Listing::default();
    let mut fits = true;
    let read = volume.list(|record| {
        fits = listing.push(&record);
        fits
    });
    if read.is_err() || !fits {
        return Ok(false);
    }
    listing.sort();
    Reply::Root(volume.root_id).write(pipe)?;
    {
        let Ok(_client) = pipe.impersonate() else {
            return Ok(false);
        };
        let nodes = listing.visible(volume.root_id, |id| volume.is_listable(id));
        send_batched(pipe, nodes, |n| n.name.len(), Reply::Nodes)?;
    }
    Reply::End(position).write(pipe)?;
    Ok(true)
}

/// Contenu d'un disque, dans deux blocs contigus : une allocation par nom coûterait
/// plusieurs fois plus de mémoire.
#[derive(Default)]
struct Listing {
    names: Vec<u16>,
    entries: Vec<Entry>,
}

struct Entry {
    parent: u64,
    id: u64,
    name_at: u32,
    name_len: u16,
    dir: bool,
}

impl Listing {
    /// `false` si le disque est trop grand pour cette représentation.
    fn push(&mut self, r: &Record) -> bool {
        let (Ok(name_at), Ok(name_len)) =
            (u32::try_from(self.names.len()), u16::try_from(r.name.len()))
        else {
            return false;
        };
        // La racine est son propre parent. Les 48 bits bas sont le numéro, le reste
        // un compteur de réemploi.
        if r.id != r.parent && r.id & 0xFFFF_FFFF_FFFF >= FIRST_USER_RECORD {
            self.names.extend_from_slice(&r.name);
            self.entries.push(Entry {
                parent: r.parent,
                id: r.id,
                name_at,
                name_len,
                dir: r.dir,
            });
        }
        true
    }

    /// À appeler une fois tout ajouté : `inside` cherche par dichotomie.
    fn sort(&mut self) {
        self.entries.sort_unstable_by_key(|e| e.parent);
    }

    fn inside(&self, dir: u64) -> &[Entry] {
        let from = self.entries.partition_point(|e| e.parent < dir);
        let len = self.entries[from..].partition_point(|e| e.parent == dir);
        &self.entries[from..from + len]
    }

    /// Descend depuis la racine en ne traversant que les dossiers que le client peut
    /// lister. Un nom situé sous un dossier interdit n'est jamais atteint.
    fn visible(&self, root: u64, listable: impl Fn(u64) -> bool) -> impl Iterator<Item = Node> {
        let mut pending = vec![root];
        // Un volume abîmé pourrait contenir une boucle.
        let mut seen = HashSet::new();
        let mut entries = [].iter();
        std::iter::from_fn(move || {
            loop {
                let Some(e) = entries.next() else {
                    let dir = pending.pop()?;
                    if seen.insert(dir) && listable(dir) {
                        entries = self.inside(dir).iter();
                    }
                    continue;
                };
                if e.dir {
                    pending.push(e.id);
                }
                let at = e.name_at as usize;
                return Some(Node {
                    id: e.id,
                    parent: e.parent,
                    dir: e.dir,
                    name: wtf8::from_wide(&self.names[at..at + usize::from(e.name_len)]),
                });
            }
        })
    }
}

/// Vrai si le client peut lister ce dossier et tous ceux qui le contiennent. Un dossier
/// ouvert à tous mais rangé dans un dossier interdit doit rester ignoré du client.
/// `known` contient au moins la racine, et retient les réponses. `parent` donne le
/// parent d'un dossier, ou `None` si le client ne peut pas le lister.
fn is_reachable(
    id: u64,
    known: &mut HashMap<u64, bool>,
    parent: impl Fn(u64) -> Option<u64>,
) -> bool {
    let mut below = Vec::new();
    let mut here = id;
    let answer = loop {
        if let Some(answer) = known.get(&here) {
            break *answer;
        }
        // Refusé d'avance : un volume abîmé pourrait contenir une boucle.
        known.insert(here, false);
        below.push(here);
        match parent(here) {
            Some(above) => here = above,
            None => break false,
        }
    };
    known.extend(below.into_iter().map(|id| (id, answer)));
    answer
}

/// Numéros des dossiers dont le contenu a changé, parmi ceux que le client peut
/// atteindre. Il les relit lui-même : aucun nom passé n'est transmis.
fn changes(pipe: &mut Pipe, drive: u8, since: Position) -> io::Result<bool> {
    let Ok((volume, now)) = Volume::open(drive) else {
        return Ok(false);
    };
    if since.journal != now.journal || since.next > now.next {
        return Ok(false);
    }
    let mut folders = HashSet::new();
    let read = volume.changes(since, |record| {
        folders.insert(record.parent);
        folders.len() <= MAX_FOLDERS
    });
    let Ok(next) = read else {
        return Ok(false);
    };
    if folders.len() > MAX_FOLDERS {
        return Ok(false);
    }
    let listable: Vec<u64> = {
        let Ok(_client) = pipe.impersonate() else {
            return Ok(false);
        };
        let mut known = HashMap::from([(volume.root_id, volume.is_listable(volume.root_id))]);
        folders
            .into_iter()
            .filter(|id| is_reachable(*id, &mut known, |id| volume.parent_if_listable(id)))
            .collect()
    };
    send_batched(pipe, listable, |_| 0, Reply::Folders)?;
    Reply::End(Position {
        journal: now.journal,
        next,
    })
    .write(pipe)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(records: &[(u64, u64, bool, &str)]) -> Listing {
        let mut out = Listing::default();
        for (id, parent, dir, name) in records {
            assert!(out.push(&Record {
                id: *id,
                parent: *parent,
                reason: 0,
                dir: *dir,
                name: name.encode_utf16().collect(),
            }));
        }
        out.sort();
        out
    }

    #[test]
    fn nothing_leaks_below_a_forbidden_folder() {
        let listing = listing(&[
            (5, 5, true, "."),
            (0, 5, false, "$MFT"),
            (11, 5, true, "$Extend"),
            (30, 11, false, "$Quota"),
            (31, 5, true, "Users"),
            (32, 31, true, "alice"),
            (33, 32, false, "secret.txt"),
            (34, 32, true, "public"),
            (35, 34, false, "dessous.txt"),
            (36, 31, false, "desktop.ini"),
            (37, 5, true, "$WinREAgent"),
            // Boucle et orphelin : jamais atteints.
            (38, 39, true, "a"),
            (39, 38, true, "b"),
            (40, 99, false, "c"),
        ]);
        let nodes: Vec<_> = listing.visible(5, |id| id != 32).collect();
        let mut names: Vec<_> = nodes
            .iter()
            .map(|n| String::from_utf8_lossy(&n.name))
            .collect();
        names.sort();
        // Le dossier interdit est lui-même visible, comme dans l'Explorateur.
        assert_eq!(names, ["$WinREAgent", "Users", "alice", "desktop.ini"]);
        // Chaque parent est envoyé avant son contenu.
        for (n, node) in nodes.iter().enumerate() {
            assert!(node.parent == 5 || nodes[..n].iter().any(|p| p.id == node.parent));
        }
    }

    #[test]
    fn a_folder_is_reachable_only_through_listable_folders() {
        // 5 racine, 31 ouvert, 32 interdit, 34 ouvert dans 32, 38 et 39 en boucle.
        let parent = |id| match id {
            31 | 36 => Some(5),
            34 => Some(32),
            35 => Some(34),
            37 => Some(31),
            38 => Some(39),
            39 => Some(38),
            _ => None,
        };
        let mut known = HashMap::from([(5, true)]);
        for (id, expected) in [
            (35, false),
            (34, false),
            (32, false),
            (37, true),
            (31, true),
            (36, true),
            (38, false),
            (39, false),
            (5, true),
            // Retenu : même réponse la seconde fois.
            (35, false),
            (37, true),
        ] {
            assert_eq!(is_reachable(id, &mut known, parent), expected, "{id}");
        }
        assert!(!is_reachable(31, &mut HashMap::from([(5, false)]), parent));
    }

    #[test]
    fn a_loop_reachable_from_the_root_ends() {
        let listing = listing(&[(30, 5, true, "a"), (31, 30, true, "b"), (30, 31, true, "a")]);
        assert_eq!(listing.visible(5, |_| true).count(), 3);
    }
}
