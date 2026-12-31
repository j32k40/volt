//! Vecteurs des passages, rangés dans un seul fichier.
//!
//! Le fichier est un en-tête suivi d'un bloc par document, ajouté à la fin. Un bloc remplacé
//! reste en place jusqu'au prochain nettoyage. Seuls les chemins et la place des blocs sont en
//! mémoire ; les vecteurs sont lus à chaque recherche.

use crate::index::Stamp;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const MAGIC: &[u8; 8] = b"VOLTVEC1";
/// Marque, empreinte du modèle, dimension.
const HEADER: u64 = 8 + 32 + 4;
/// Longueur et somme de contrôle, avant chaque bloc.
const PREFIX: u64 = 8;
/// Au-delà, le fichier est abîmé : rien d'aussi grand n'est écrit.
const MAX_BLOCK: usize = 16 << 20;
const BUFFER: usize = 1 << 20;
const MAX_DIMENSION: usize = 4_096;

/// Modèle qui a produit les vecteurs : ceux de deux modèles ne se comparent pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    /// SHA-256 de son fichier.
    pub hash: [u8; 32],
    pub dimension: usize,
}

/// Passage le plus proche dans un document.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub path: Vec<u8>,
    pub stamp: Stamp,
    /// Place du passage dans le texte.
    pub range: Range<usize>,
    /// De -1 à 1.
    pub score: f32,
}

#[derive(Clone, Copy)]
struct Place {
    stamp: Stamp,
    at: u64,
    /// Avec sa longueur et sa somme de contrôle.
    len: u64,
}

struct State {
    /// Absent juste après un remplacement : il est rouvert à la prochaine demande.
    file: Option<File>,
    end: u64,
    live: HashMap<Vec<u8>, Place>,
}

pub struct Vectors {
    path: PathBuf,
    model: Model,
    state: Mutex<State>,
}

impl State {
    fn file(&mut self, path: &Path) -> io::Result<&File> {
        if self.file.is_none() {
            self.file = Some(OpenOptions::new().read(true).write(true).open(path)?);
        }
        self.file.as_ref().ok_or_else(|| ErrorKind::NotFound.into())
    }
}

impl Vectors {
    /// Rouvre un fichier existant, quel que soit son modèle. `None` s'il n'y en a pas.
    pub fn reopen(path: &Path) -> io::Result<Option<Self>> {
        let mut head = [0; HEADER as usize];
        let read = File::open(path).and_then(|mut file| file.read_exact(&mut head));
        match read {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof) => {
                return Ok(None);
            }
            other => other?,
        }
        let (mut hash, mut size) = ([0; 32], [0; 4]);
        hash.copy_from_slice(&head[8..40]);
        size.copy_from_slice(&head[40..]);
        let dimension = u32::from_le_bytes(size) as usize;
        let model = Model { hash, dimension };
        if header(model) != head || !(1..=MAX_DIMENSION).contains(&dimension) {
            return Ok(None);
        }
        Self::open(path, model).map(Some)
    }

    pub fn model(&self) -> Model {
        self.model
    }

    /// Ouvre le fichier `path`. Il est refait s'il vient d'un autre modèle, et coupé au
    /// premier bloc abîmé.
    pub fn open(path: &Path, model: Model) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut end = HEADER;
        let mut live = HashMap::new();
        let mut reader = BufReader::with_capacity(BUFFER, &file);
        let mut head = [0; HEADER as usize];
        let known = match reader.read_exact(&mut head) {
            Ok(()) => head == header(model),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => false,
            Err(e) => return Err(e),
        };
        if known {
            while let Some(bytes) = read_block(&mut reader)? {
                let Some(block) = Block::parse(&bytes, model.dimension) else {
                    break;
                };
                let place = Place {
                    stamp: block.stamp,
                    at: end,
                    len: PREFIX + bytes.len() as u64,
                };
                live.insert(block.path.to_vec(), place);
                end += place.len;
            }
            file.set_len(end)?;
        } else {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header(model))?;
        }
        let state = State {
            file: Some(file),
            end,
            live,
        };
        Ok(Self {
            path: path.to_owned(),
            model,
            state: Mutex::new(state),
        })
    }

    pub fn known(&self) -> HashMap<Vec<u8>, Stamp> {
        let state = self.lock();
        let stamps = state.live.iter().map(|(p, place)| (p.clone(), place.stamp));
        stamps.collect()
    }

    /// Ajoute ou remplace un document. Un document sans passage est retenu aussi, pour ne
    /// pas être préparé de nouveau.
    pub fn put(
        &self,
        path: &[u8],
        stamp: Stamp,
        passages: &[(Range<usize>, Vec<f32>)],
    ) -> io::Result<()> {
        let invalid = || io::Error::from(ErrorKind::InvalidInput);
        let mut bytes = Vec::new();
        bytes.extend(
            u32::try_from(path.len())
                .map_err(|_| invalid())?
                .to_le_bytes(),
        );
        bytes.extend(path);
        bytes.extend(stamp.modified.to_le_bytes());
        bytes.extend(stamp.size.to_le_bytes());
        for (range, vector) in passages {
            if vector.len() != self.model.dimension {
                return Err(invalid());
            }
            for side in [range.start, range.end] {
                bytes.extend(u32::try_from(side).map_err(|_| invalid())?.to_le_bytes());
            }
            bytes.extend(shrink(vector).flat_map(i8::to_le_bytes));
        }
        if bytes.len() > MAX_BLOCK {
            return Err(invalid());
        }
        let mut state = self.lock();
        let at = state.end;
        // Après une écriture coupée (disque plein), le bloc suivant repart du même endroit.
        let mut file = state.file(&self.path)?;
        file.seek(SeekFrom::Start(at))?;
        write_block(&mut file, &bytes)?;
        let len = PREFIX + bytes.len() as u64;
        state.end += len;
        state.live.insert(path.to_vec(), Place { stamp, at, len });
        Ok(())
    }

    /// Ne garde que les documents voulus, et efface les autres du fichier. Donne le nombre
    /// de documents oubliés.
    pub fn retain(&self, keep: impl Fn(&[u8], Stamp) -> bool) -> io::Result<usize> {
        let mut state = self.lock();
        let before = state.live.len();
        // Oubliés tout de suite : si l'écriture échoue, ils ne seront au moins plus montrés.
        state.live.retain(|path, place| keep(path, place.stamp));
        let removed = before - state.live.len();
        if HEADER + state.live.values().map(|p| p.len).sum::<u64>() == state.end {
            return Ok(removed);
        }
        // Les places actuelles restent valables tant que le fichier n'est pas remplacé.
        let mut places: Vec<(Vec<u8>, Place)> =
            state.live.iter().map(|(p, at)| (p.clone(), *at)).collect();
        places.sort_by_key(|(_, place)| place.at);

        let other = self.path.with_extension("new");
        let mut out = BufWriter::with_capacity(BUFFER, File::create(&other)?);
        out.write_all(&header(self.model))?;
        let mut end = HEADER;
        {
            let mut reader = BufReader::with_capacity(BUFFER, state.file(&self.path)?);
            reader.seek(SeekFrom::Start(0))?;
            let mut at = 0;
            for (_, place) in &mut places {
                reader.seek_relative((place.at - at) as i64)?;
                let bytes = read_block(&mut reader)?.ok_or(ErrorKind::InvalidData)?;
                at = place.at + place.len;
                write_block(&mut out, &bytes)?;
                place.at = end;
                end += place.len;
            }
        }
        let file = out.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        drop(file);
        // Windows refuse de remplacer un fichier ouvert : il est lâché, puis rouvert à la
        // demande suivante. En cas d'échec, l'ancien reste donc en service.
        state.file = None;
        if let Err(e) = std::fs::rename(&other, &self.path) {
            let _ = std::fs::remove_file(&other);
            return Err(e);
        }
        state.live = places.into_iter().collect();
        state.end = end;
        Ok(removed)
    }

    /// Documents les plus proches de `query`, du plus proche au moins proche, un seul
    /// passage chacun. Ceux que refuse `keep` ne prennent pas la place des autres.
    pub fn nearest(
        &self,
        query: &[f32],
        limit: usize,
        min_score: f32,
        keep: &dyn Fn(&[u8], Stamp) -> bool,
    ) -> io::Result<Vec<Near>> {
        if query.len() != self.model.dimension {
            return Err(ErrorKind::InvalidInput.into());
        }
        let query: Vec<i8> = shrink(query).collect();
        let mut found: Vec<Near> = Vec::new();
        let mut state = self.lock();
        state.file(&self.path)?;
        let state = &*state;
        let file = state.file.as_ref().ok_or(ErrorKind::NotFound)?;
        let mut reader = BufReader::with_capacity(BUFFER, file);
        reader.seek(SeekFrom::Start(HEADER))?;
        let mut at = HEADER;
        while at < state.end {
            let bytes = read_block(&mut reader)?.ok_or(ErrorKind::InvalidData)?;
            let block = Block::parse(&bytes, self.model.dimension).ok_or(ErrorKind::InvalidData)?;
            let live = state.live.get(block.path).is_some_and(|p| p.at == at)
                && keep(block.path, block.stamp);
            at += PREFIX + bytes.len() as u64;
            let best = block
                .passages()
                .map(|(range, vector)| (dot(&query, vector), range))
                .max_by_key(|(score, _)| *score);
            let Some((score, range)) = best.filter(|_| live) else {
                continue;
            };
            let score = score as f32 / (SCALE * SCALE);
            let last = found.last().map_or(f32::MIN, |n| n.score);
            if score < min_score || (found.len() >= limit && score <= last) {
                continue;
            }
            let rank = found.partition_point(|n| n.score >= score);
            let near = Near {
                path: block.path.to_vec(),
                stamp: block.stamp,
                range,
                score,
            };
            found.insert(rank, near);
            found.truncate(limit);
        }
        Ok(found)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn header(model: Model) -> [u8; HEADER as usize] {
    let mut out = [0; HEADER as usize];
    out[..8].copy_from_slice(MAGIC);
    out[8..40].copy_from_slice(&model.hash);
    out[40..].copy_from_slice(&(model.dimension as u32).to_le_bytes());
    out
}

fn write_block(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&crc32fast::hash(bytes).to_le_bytes())?;
    out.write_all(bytes)
}

/// `None` à la fin du fichier, ou si le bloc est abîmé.
fn read_block(reader: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let ended = |e: io::Error| match e.kind() {
        ErrorKind::UnexpectedEof => Ok(None),
        _ => Err(e),
    };
    let mut prefix = [0; PREFIX as usize];
    if let Err(e) = reader.read_exact(&mut prefix) {
        return ended(e);
    }
    let [a, b, c, d, sum @ ..] = prefix;
    let len = u32::from_le_bytes([a, b, c, d]) as usize;
    if len > MAX_BLOCK {
        return Ok(None);
    }
    let mut bytes = vec![0; len];
    if let Err(e) = reader.read_exact(&mut bytes) {
        return ended(e);
    }
    Ok((crc32fast::hash(&bytes) == u32::from_le_bytes(sum)).then_some(bytes))
}

struct Block<'a> {
    path: &'a [u8],
    stamp: Stamp,
    dimension: usize,
    rest: &'a [u8],
}

impl<'a> Block<'a> {
    fn parse(bytes: &'a [u8], dimension: usize) -> Option<Self> {
        let (len, bytes) = bytes.split_first_chunk::<4>()?;
        let (path, bytes) = bytes.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        let (modified, bytes) = bytes.split_first_chunk::<8>()?;
        let (size, rest) = bytes.split_first_chunk::<8>()?;
        rest.len().is_multiple_of(8 + dimension).then_some(Self {
            path,
            stamp: Stamp {
                modified: u64::from_le_bytes(*modified),
                size: u64::from_le_bytes(*size),
            },
            dimension,
            rest,
        })
    }

    fn passages(&self) -> impl Iterator<Item = (Range<usize>, &'a [u8])> {
        self.rest.chunks_exact(8 + self.dimension).map(|chunk| {
            let side = |i: usize| {
                u32::from_le_bytes([chunk[i], chunk[i + 1], chunk[i + 2], chunk[i + 3]]) as usize
            };
            (side(0)..side(4), &chunk[8..])
        })
    }
}

const SCALE: f32 = 127.0;

/// Ramène le vecteur à une longueur de 1, puis chaque nombre à un octet : quatre fois moins
/// de place, pour un ordre des résultats presque identique.
fn shrink(vector: &[f32]) -> impl Iterator<Item = i8> {
    let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    let scale = if length > 0.0 { SCALE / length } else { 0.0 };
    vector.iter().map(move |x| (x * scale).round() as i8)
}

fn dot(a: &[i8], b: &[u8]) -> i32 {
    let product = |(a, b): (&i8, &u8)| i32::from(*a) * i32::from(*b as i8);
    a.iter().zip(b).map(product).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: Model = Model {
        hash: [7; 32],
        dimension: 3,
    };

    fn stamp(n: u64) -> Stamp {
        Stamp {
            modified: n,
            size: n,
        }
    }

    fn open(dir: &tempfile::TempDir) -> Vectors {
        Vectors::open(&dir.path().join("sens"), MODEL).unwrap()
    }

    fn names(v: &Vectors, query: [f32; 3]) -> Vec<String> {
        let near = v.nearest(&query, 10, 0.5, &|_, _| true).unwrap();
        near.into_iter()
            .map(|n| String::from_utf8(n.path).unwrap())
            .collect()
    }

    fn sample(v: &Vectors) {
        v.put(b"auto", stamp(1), &[(0..5, vec![1.0, 0.0, 0.0])])
            .unwrap();
        let two = [(0..4, vec![0.0, 0.0, 9.0]), (6..9, vec![0.8, 0.6, 0.0])];
        v.put(b"mixte", stamp(2), &two).unwrap();
        v.put(b"vide", stamp(3), &[]).unwrap();
    }

    #[test]
    fn finds_the_nearest_passage_of_each_document() {
        let dir = tempfile::tempdir().unwrap();
        let v = open(&dir);
        sample(&v);
        let near = v.nearest(&[2.0, 0.0, 0.0], 10, 0.5, &|_, _| true).unwrap();
        assert_eq!(near.len(), 2);
        assert_eq!(
            (&near[0].path[..], near[0].range.clone()),
            (&b"auto"[..], 0..5)
        );
        assert_eq!(
            (&near[1].path[..], near[1].range.clone()),
            (&b"mixte"[..], 6..9)
        );
        assert!((near[0].score - 1.0).abs() < 0.01);
        assert!((near[1].score - 0.8).abs() < 0.02);
        assert_eq!(
            v.nearest(&[2.0, 0.0, 0.0], 1, 0.5, &|_, _| true)
                .unwrap()
                .len(),
            1
        );
        assert!(
            v.nearest(&[2.0, 0.0, 0.0], 0, 0.5, &|_, _| true)
                .unwrap()
                .is_empty()
        );
        assert!(names(&v, [0.0, -1.0, 0.0]).is_empty());
        assert!(v.nearest(&[1.0], 1, 0.0, &|_, _| true).is_err());
        // Un document refusé ne prend pas la seule place.
        let other = v.nearest(&[2.0, 0.0, 0.0], 1, 0.5, &|path, _| path != b"auto");
        assert_eq!(other.unwrap()[0].path, b"mixte");
        assert!(v.put(b"x", stamp(1), &[(0..1, vec![1.0])]).is_err());
    }

    #[test]
    fn survives_reopening_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let v = open(&dir);
        sample(&v);
        v.put(b"auto", stamp(9), &[(0..5, vec![0.0, 1.0, 0.0])])
            .unwrap();
        for v in [v, open(&dir)] {
            assert_eq!(names(&v, [1.0, 0.0, 0.0]), ["mixte"]);
            assert_eq!(v.known()[&b"auto"[..]], stamp(9));
            assert_eq!(v.known().len(), 3);
        }
    }

    #[test]
    fn forgotten_documents_leave_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let v = open(&dir);
        sample(&v);
        v.put(b"mixte", stamp(4), &[(0..2, vec![0.0, 1.0, 0.0])])
            .unwrap();
        assert_eq!(v.retain(|path, _| path != b"auto").unwrap(), 1);
        let bytes = std::fs::read(dir.path().join("sens")).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"auto"));
        // L'ancienne version de « mixte » a disparu aussi.
        assert_eq!(bytes.windows(5).filter(|w| w == b"mixte").count(), 1);
        assert_eq!(v.retain(|_, _| true).unwrap(), 0);
        v.put(b"neuf", stamp(5), &[(0..2, vec![1.0, 0.0, 0.0])])
            .unwrap();
        for v in [v, open(&dir)] {
            assert_eq!(names(&v, [1.0, 0.0, 0.0]), ["neuf"]);
            assert_eq!(names(&v, [0.0, 1.0, 0.0]), ["mixte"]);
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_keeps_what_precedes_the_damage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sens");
        sample(&open(&dir));
        let whole = std::fs::read(&path).unwrap();
        for len in 0..whole.len() {
            std::fs::write(&path, &whole[..len]).unwrap();
            let v = open(&dir);
            assert!(v.known().len() < 3);
            v.put(b"neuf", stamp(5), &[(0..2, vec![1.0, 0.0, 0.0])])
                .unwrap();
            assert!(names(&open(&dir), [1.0, 0.0, 0.0]).contains(&"neuf".into()));
        }
        for at in 0..whole.len() {
            let mut bad = whole.clone();
            bad[at] ^= 0x40;
            std::fs::write(&path, bad).unwrap();
            assert!(open(&dir).known().len() < 3, "octet {at}");
        }
    }

    #[test]
    fn another_model_starts_afresh() {
        let dir = tempfile::tempdir().unwrap();
        sample(&open(&dir));
        let other = Model {
            hash: [8; 32],
            ..MODEL
        };
        let path = dir.path().join("sens");
        assert_eq!(Vectors::reopen(&path).unwrap().unwrap().known().len(), 3);
        let v = Vectors::open(&path, other).unwrap();
        assert!(v.known().is_empty());
        assert_eq!(Vectors::reopen(&path).unwrap().unwrap().model(), other);
        assert!(Vectors::reopen(&dir.path().join("rien")).unwrap().is_none());
    }
}
