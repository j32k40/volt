//! Réponses du service NTFS, appliquées à l'index.

use crate::scan::{from_bytes, is_system_folder};
use crate::{Id, NameIndex, SEPARATOR};
use std::collections::HashMap;
use std::io::{self, Read};
use volt_core::files::Change;
use volt_core::volume::{Moved, Position, Reply};

fn refuse(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Remplit `index` avec la liste d'un disque. En cas d'erreur, ce disque est retiré
/// de l'index : l'appelant le parcourt alors lui-même.
pub fn list(index: &mut NameIndex, drive: u8, input: &mut impl Read) -> io::Result<Position> {
    let root = index
        .insert(None, &[drive, b':'], true)
        .map_err(io::Error::other)?;
    let done = fill(index, root, input);
    if done.is_err() {
        index.remove(root);
    }
    done
}

fn fill(index: &mut NameIndex, root: Id, input: &mut impl Read) -> io::Result<Position> {
    let Reply::Root(id) = Reply::read(input)? else {
        return Err(refuse("racine attendue"));
    };
    let mut dirs = HashMap::from([(id, root)]);
    loop {
        match Reply::read(input)? {
            Reply::Nodes(nodes) => {
                for n in nodes {
                    // Parent inconnu : contenu d'un dossier écarté juste dessous.
                    let Some(parent) = dirs.get(&n.parent).copied() else {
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
                    if n.dir {
                        dirs.insert(n.id, at);
                    }
                }
            }
            Reply::End(position) => return Ok(position),
            _ => return Err(refuse("réponse inattendue")),
        }
    }
}

/// Changements survenus depuis la position demandée.
pub fn changes(input: &mut impl Read) -> io::Result<(Vec<Change>, Position)> {
    let mut out = Vec::new();
    loop {
        match Reply::read(input)? {
            Reply::Moved(moved) => out.extend(moved.into_iter().map(|m| match m {
                Moved::Added(p) => Change::Added(from_bytes(&p).into()),
                Moved::Removed(p) => Change::Removed(from_bytes(&p).into()),
            })),
            Reply::End(position) => return Ok((out, position)),
            _ => return Err(refuse("réponse inattendue")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let mut index = NameIndex::new();
        assert_eq!(list(&mut index, b'C', &mut &b[..]).unwrap(), AT);
        let path = [&b"C:"[..], b"Users", b"photo.jpg"].join(&SEPARATOR);
        assert!(index.find_path(&path).is_some());
        assert!(index.search("effacé", 5, &|| false).unwrap().is_empty());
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
            let mut index = NameIndex::new();
            assert!(list(&mut index, b'C', &mut &b[..]).is_err());
            assert!(index.find_path(b"C:").is_none());
        }
        assert!(changes(&mut &message(&[Reply::Unavailable])[..]).is_err());
    }
}
