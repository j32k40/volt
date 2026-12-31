//! Protocole du service d'indexation NTFS, sur un canal nommé.
//!
//! Le service ne sait répondre qu'à deux questions, toutes deux en lecture : la
//! liste des noms d'un disque, et les noms changés depuis une position du journal.
//! Un message est précédé de sa longueur (u32), vérifiée avant toute allocation.

use std::io::{self, Read, Write};

const MAX_REQUEST: usize = 32;
const MAX_REPLY: usize = 1 << 20;
/// Taille à partir de laquelle un lot est envoyé.
const BATCH: usize = 256 << 10;

/// Position dans le journal d'un disque. `journal` change s'il est recréé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub journal: u64,
    pub next: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// `drive` est une lettre de A à Z.
    List {
        drive: u8,
    },
    Changes {
        drive: u8,
        since: Position,
    },
}

/// Fichier ou dossier. Un parent est toujours envoyé avant son contenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub id: u64,
    pub parent: u64,
    pub dir: bool,
    /// WTF-8.
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    Added(Vec<u8>),
    Removed(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Racine du disque : le parent des premiers `Node`.
    Root(u64),
    Nodes(Vec<Node>),
    Moved(Vec<Moved>),
    End(Position),
    /// Impossible de répondre : disque absent, pas en NTFS, ou journal trop
    /// ancien. Volt parcourt alors le disque lui-même.
    Unavailable,
}

fn refuse(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn write_message(out: &mut impl Write, body: &[u8], max: usize) -> io::Result<()> {
    if body.len() > max {
        return Err(refuse("message trop long"));
    }
    // En une fois : une seule écriture sur le canal par message.
    let mut message = Vec::with_capacity(4 + body.len());
    message.extend((body.len() as u32).to_le_bytes());
    message.extend(body);
    out.write_all(&message)
}

fn read_message(input: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > max {
        return Err(refuse("message trop long"));
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    Ok(body)
}

/// Lecture bornée d'un message déjà reçu.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| refuse("message tronqué"))?;
        self.0 = tail;
        Ok(head)
    }

    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u64(&mut self) -> io::Result<u64> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes(
            b.try_into().map_err(|_| refuse("message tronqué"))?,
        ))
    }

    fn text(&mut self) -> io::Result<Vec<u8>> {
        let b = self.take(2)?;
        let text = self.take(usize::from(u16::from_le_bytes([b[0], b[1]])))?;
        // Refuse aussi ce que Windows ne pourrait pas produire.
        if crate::wtf8::to_wide(text).is_none_or(|w| w.contains(&0)) {
            return Err(refuse("nom invalide"));
        }
        Ok(text.to_vec())
    }

    fn end(self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(refuse("octets en trop"))
        }
    }
}

fn drive(letter: u8) -> io::Result<u8> {
    if letter.is_ascii_uppercase() {
        Ok(letter)
    } else {
        Err(refuse("disque invalide"))
    }
}

impl Request {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut b = Vec::new();
        match self {
            Self::List { drive } => b.extend([1, *drive]),
            Self::Changes { drive, since } => {
                b.extend([2, *drive]);
                b.extend(since.journal.to_le_bytes());
                b.extend(since.next.to_le_bytes());
            }
        }
        write_message(out, &b, MAX_REQUEST)
    }

    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        let body = read_message(input, MAX_REQUEST)?;
        let mut c = Cursor(&body);
        let request = match c.u8()? {
            1 => Self::List {
                drive: drive(c.u8()?)?,
            },
            2 => Self::Changes {
                drive: drive(c.u8()?)?,
                since: Position {
                    journal: c.u64()?,
                    next: c.u64()? as i64,
                },
            },
            _ => return Err(refuse("demande inconnue")),
        };
        c.end()?;
        Ok(request)
    }
}

impl Reply {
    pub fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let mut b = Vec::new();
        match self {
            Self::Root(id) => {
                b.push(1);
                b.extend(id.to_le_bytes());
            }
            Self::Nodes(nodes) => {
                b.push(2);
                for n in nodes {
                    b.extend(n.id.to_le_bytes());
                    b.extend(n.parent.to_le_bytes());
                    b.push(u8::from(n.dir));
                    put_text(&mut b, &n.name)?;
                }
            }
            Self::Moved(list) => {
                b.push(3);
                for m in list {
                    let (tag, path) = match m {
                        Moved::Added(p) => (1, p),
                        Moved::Removed(p) => (2, p),
                    };
                    b.push(tag);
                    put_text(&mut b, path)?;
                }
            }
            Self::End(p) => {
                b.push(4);
                b.extend(p.journal.to_le_bytes());
                b.extend(p.next.to_le_bytes());
            }
            Self::Unavailable => b.push(5),
        }
        write_message(out, &b, MAX_REPLY)
    }

    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        let body = read_message(input, MAX_REPLY)?;
        let mut c = Cursor(&body);
        let reply = match c.u8()? {
            1 => Self::Root(c.u64()?),
            2 => {
                let mut nodes = Vec::new();
                while !c.0.is_empty() {
                    nodes.push(Node {
                        id: c.u64()?,
                        parent: c.u64()?,
                        dir: c.u8()? != 0,
                        name: c.text()?,
                    });
                }
                Self::Nodes(nodes)
            }
            3 => {
                let mut list = Vec::new();
                while !c.0.is_empty() {
                    list.push(match c.u8()? {
                        1 => Moved::Added(c.text()?),
                        2 => Moved::Removed(c.text()?),
                        _ => return Err(refuse("changement inconnu")),
                    });
                }
                Self::Moved(list)
            }
            4 => Self::End(Position {
                journal: c.u64()?,
                next: c.u64()? as i64,
            }),
            5 => Self::Unavailable,
            _ => return Err(refuse("réponse inconnue")),
        };
        c.end()?;
        Ok(reply)
    }
}

fn put_text(b: &mut Vec<u8>, text: &[u8]) -> io::Result<()> {
    let len = u16::try_from(text.len()).map_err(|_| refuse("nom trop long"))?;
    b.extend(len.to_le_bytes());
    b.extend(text);
    Ok(())
}

/// Envoie des éléments par lots, sans dépasser la taille d'un message.
pub fn send_batched<T>(
    out: &mut impl Write,
    items: impl IntoIterator<Item = T>,
    size: impl Fn(&T) -> usize,
    wrap: impl Fn(Vec<T>) -> Reply,
) -> io::Result<()> {
    let (mut batch, mut total) = (Vec::new(), 0);
    for item in items {
        total += size(&item) + 24;
        batch.push(item);
        if total >= BATCH {
            wrap(std::mem::take(&mut batch)).write(out)?;
            total = 0;
        }
    }
    if batch.is_empty() {
        Ok(())
    } else {
        wrap(batch).write(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Position = Position {
        journal: u64::MAX,
        next: -5,
    };

    #[test]
    fn round_trip() {
        for r in [
            Request::List { drive: b'C' },
            Request::Changes {
                drive: b'Z',
                since: AT,
            },
        ] {
            let mut b = Vec::new();
            r.write(&mut b).unwrap();
            assert_eq!(Request::read(&mut &b[..]).unwrap(), r);
        }
        let node = Node {
            id: 1,
            parent: 5,
            dir: true,
            name: "été".into(),
        };
        for r in [
            Reply::Root(5),
            Reply::Nodes(vec![node.clone(), node]),
            Reply::Moved(vec![
                Moved::Added(b"C:\\a".to_vec()),
                Moved::Removed(b"C:\\b".to_vec()),
            ]),
            Reply::End(AT),
            Reply::Unavailable,
        ] {
            let mut b = Vec::new();
            r.write(&mut b).unwrap();
            assert_eq!(Reply::read(&mut &b[..]).unwrap(), r);
            for cut in 0..b.len() {
                assert!(Reply::read(&mut &b[..cut]).is_err());
            }
        }
    }

    #[test]
    fn hostile_requests_are_refused() {
        let ask = |body: &[u8]| {
            let mut b = (body.len() as u32).to_le_bytes().to_vec();
            b.extend(body);
            Request::read(&mut &b[..])
        };
        assert!(ask(b"\x01C").is_ok());
        for bad in [
            &b""[..],
            b"\x01",
            b"\x01c",
            b"\x01\\",
            b"\x01C ",
            b"\x02C",
            b"\x03C",
            b"\x00",
        ] {
            assert!(ask(bad).is_err(), "{bad:?}");
        }
        assert!(Request::read(&mut &[0xFF; 8][..]).is_err());
    }

    #[test]
    fn large_lists_are_split() {
        let nodes = (0..50_000).map(|id| Node {
            id,
            parent: 5,
            dir: false,
            name: vec![b'a'; 200],
        });
        let mut b = Vec::new();
        send_batched(&mut b, nodes, |n| n.name.len(), Reply::Nodes).unwrap();
        let (mut rest, mut count, mut messages) = (&b[..], 0, 0);
        while !rest.is_empty() {
            let Reply::Nodes(n) = Reply::read(&mut rest).unwrap() else {
                panic!()
            };
            count += n.len();
            messages += 1;
        }
        assert_eq!(count, 50_000);
        assert!(messages > 10);
    }
}
