//! Réponses du service NTFS, appliquées à l'index.

use crate::scan::{LOT, Seen, forget_since, is_system_folder, read_lock, write_lock};
use crate::{NameIndex, SEPARATOR};
use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::RwLock;
use volt_core::volume::{Position, Reply};

fn refuse(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Ajoute à `index`, qui reste utilisable pendant ce temps, la liste d'un disque, et note
/// dans `seen` ce qui y était déjà. En cas d'erreur, tout ce qui a été ajouté est retiré :
/// l'appelant parcourt alors ce disque lui-même.
pub fn list(
    index: &RwLock<NameIndex>,
    drive: u8,
    input: &mut impl Read,
    seen: &mut Seen,
) -> io::Result<Position> {
    let known = read_lock(index).entry_parent.len();
    let done = fill(index, drive, input, seen);
    if done.is_err() {
        // Avec les changements survenus entre-temps : l'appelant les applique de nouveau.
        forget_since(index, known);
    }
    done
}

fn fill(
    index: &RwLock<NameIndex>,
    drive: u8,
    input: &mut impl Read,
    seen: &mut Seen,
) -> io::Result<Position> {
    let Reply::Root(id) = Reply::read(input)? else {
        return Err(refuse("racine attendue"));
    };
    let root = write_lock(index)
        .insert(None, &[drive, b':'], true)
        .map_err(io::Error::other)?;
    seen.mark(root);
    let mut dirs = HashMap::from([(id, root)]);
    loop {
        match Reply::read(input)? {
            Reply::Nodes(nodes) => {
                for lot in nodes.chunks(LOT) {
                    let mut index = write_lock(index);
                    for n in lot {
                        // Parent inconnu : contenu d'un dossier écarté juste dessous, ou
                        // retiré entre-temps.
                        let parent = dirs.get(&n.parent).copied();
                        let Some(parent) = parent.filter(|p| index.exists(*p)) else {
                            continue;
                        };
                        if n.name.is_empty() || n.name.contains(&SEPARATOR) {
                            return Err(refuse("nom invalide"));
                        }
                        if is_system_folder(&n.name) {
                            continue;
                        }
                        let at = index
                            .insert(Some(parent), &n.name, n.dir)
                            .map_err(io::Error::other)?;
                        seen.mark(at);
                        if n.dir {
                            dirs.insert(n.id, at);
                        }
                    }
                }
            }
            Reply::End(position) => return Ok(position),
            _ => return Err(refuse("réponse inattendue")),
        }
    }
}

/// Numéros des dossiers dont le contenu a changé depuis la position demandée.
pub fn changes(input: &mut impl Read) -> io::Result<(Vec<u64>, Position)> {
    let mut out = Vec::new();
    loop {
        match Reply::read(input)? {
            Reply::Folders(ids) => out.extend(ids),
            Reply::End(position) => return Ok((out, position)),
            _ => return Err(refuse("réponse inattendue")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::forget_unseen;
    use std::path::Path;
    use volt_core::volume::Node;

    const AT: Position = Position {
        journal: 7,
        next: 9,
    };

    fn node(id: u64, parent: u64, dir: bool, name: &str) -> Node {
        Node {
            id,
            parent,
            dir,
            name: name.into(),
        }
    }

    fn message(replies: &[Reply]) -> Vec<u8> {
        let mut b = Vec::new();
        for r in replies {
            r.write(&mut b).unwrap();
        }
        b
    }

    #[test]
    fn list_fills_the_index() {
        let nodes = vec![
            node(30, 5, true, "Users"),
            node(31, 30, false, "photo.jpg"),
            node(32, 5, true, "$Recycle.Bin"),
            node(33, 32, false, "effacé.txt"),
        ];
        let b = message(&[Reply::Root(5), Reply::Nodes(nodes), Reply::End(AT)]);
        let index = RwLock::new(NameIndex::new());
        let mut seen = Seen::new(&index, Path::new("C:"));
        assert_eq!(list(&index, b'C', &mut &b[..], &mut seen).unwrap(), AT);
        let index = index.into_inner().unwrap();
        let path = [&b"C:"[..], b"Users", b"photo.jpg"].join(&SEPARATOR);
        assert!(index.find_path(&path).is_some());
        assert!(index.search("effacé", 5, &|| false).unwrap().is_empty());
    }

    #[test]
    fn listing_again_in_place_forgets_what_is_gone() {
        let index = RwLock::new(NameIndex::new());
        let read = |nodes: Vec<Node>| {
            let b = message(&[Reply::Root(5), Reply::Nodes(nodes), Reply::End(AT)]);
            let mut seen = Seen::new(&index, Path::new("C:"));
            list(&index, b'C', &mut &b[..], &mut seen).unwrap();
            forget_unseen(&index, &seen);
            index.read().unwrap().len()
        };
        let users = || node(30, 5, true, "Users");
        let first = vec![
            users(),
            node(31, 30, true, "a"),
            node(32, 31, false, "b.txt"),
        ];
        assert_eq!(read(first), 4);
        // Un autre disque n'est pas concerné.
        write_lock(&index).insert(None, b"D:", true).unwrap();
        assert_eq!(read(vec![users(), node(40, 30, false, "c.txt")]), 4);
        let index = index.read().unwrap();
        assert_eq!(index.search("b.txt", 5, &|| false).unwrap(), []);
        assert_eq!(index.search("c.txt", 5, &|| false).unwrap().len(), 1);
    }

    #[test]
    fn a_broken_answer_leaves_nothing_behind() {
        let start = [
            Reply::Root(5),
            Reply::Nodes(vec![node(30, 5, false, "a.txt")]),
        ];
        let bad = Reply::Nodes(vec![node(
            31,
            5,
            false,
            &format!("..{}b", SEPARATOR as char),
        )]);
        for tail in [vec![], vec![Reply::Unavailable], vec![bad, Reply::End(AT)]] {
            let b = message(&[&start[..], &tail].concat());
            let index = RwLock::new(NameIndex::new());
            let mut seen = Seen::new(&index, Path::new("C:"));
            assert!(list(&index, b'C', &mut &b[..], &mut seen).is_err());
            assert!(index.into_inner().unwrap().is_empty());
        }
        assert!(changes(&mut &message(&[Reply::Unavailable])[..]).is_err());
    }
}
