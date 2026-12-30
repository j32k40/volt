//! Format disque de l'index : en-tête, colonnes, somme de contrôle.

use crate::{DIR_BIT, NONE, NameIndex, ROOT, hash};
use hashbrown::HashTable;
use std::io::{self, Write};
use xxhash_rust::xxh3::Xxh3;

const MAGIC: &[u8; 8] = b"VOLTNIX\x01";
const HEADER: usize = 8 + 3 * 8;
const SUM: usize = 8;

/// Fichier absent, tronqué, altéré ou d'une autre version : à reconstruire.
#[derive(Debug, PartialEq, Eq)]
pub struct LoadError;

struct Summed<W> {
    out: W,
    sum: Xxh3,
}

impl<W: Write> Summed<W> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sum.update(bytes);
        self.out.write_all(bytes)
    }

    fn column(&mut self, values: &[u32]) -> io::Result<()> {
        let mut buf = Vec::with_capacity(4 * 4096);
        for part in values.chunks(4096) {
            buf.clear();
            buf.extend(part.iter().flat_map(|v| v.to_le_bytes()));
            self.put(&buf)?;
        }
        Ok(())
    }
}

impl NameIndex {
    /// Écrit l'index, sans les entrées supprimées.
    pub fn save(&self, out: impl Write) -> io::Result<()> {
        if self.record_entry.len() != self.live || !self.all_reachable() {
            return self.compact().write(out);
        }
        self.write(out)
    }

    fn all_reachable(&self) -> bool {
        (0..self.entry_parent.len() as u32).all(|id| self.is_reachable(id))
    }

    fn write(&self, out: impl Write) -> io::Result<()> {
        let mut w = Summed {
            out,
            sum: Xxh3::new(),
        };
        w.put(MAGIC)?;
        for n in [self.live, self.folded.len(), self.original.len()] {
            w.put(&(n as u64).to_le_bytes())?;
        }
        // Sans trou, enregistrement et entrée peuvent différer d'ordre après un
        // renommage : les deux sens sont écrits à partir de `record_entry`.
        w.column(&self.folded_at)?;
        w.column(&self.original_at)?;
        w.column(&self.record_entry)?;
        w.column(&self.entry_parent)?;
        w.put(&self.folded)?;
        w.put(&self.original)?;
        let sum = w.sum.digest();
        w.out.write_all(&sum.to_le_bytes())?;
        w.out.flush()
    }

    /// Relit un index. Toutes les longueurs et références sont vérifiées : un
    /// fichier forgé donne une erreur, jamais un accès hors limites.
    pub fn load(bytes: &[u8]) -> Result<Self, LoadError> {
        let body_len = bytes.len().checked_sub(SUM).ok_or(LoadError)?;
        let (body, sum) = bytes.split_at(body_len);
        if body.len() < HEADER || &body[..8] != MAGIC {
            return Err(LoadError);
        }
        let mut hasher = Xxh3::new();
        hasher.update(body);
        if hasher.digest().to_le_bytes() != sum {
            return Err(LoadError);
        }
        let size = |n: usize| -> Result<usize, LoadError> {
            let raw = body[8 + n * 8..16 + n * 8]
                .try_into()
                .map_err(|_| LoadError)?;
            usize::try_from(u64::from_le_bytes(raw)).map_err(|_| LoadError)
        };
        let (count, folded_len, original_len) = (size(0)?, size(1)?, size(2)?);
        let expected = count
            .checked_mul(16)
            .and_then(|n| n.checked_add(HEADER))
            .and_then(|n| n.checked_add(folded_len))
            .and_then(|n| n.checked_add(original_len));
        if expected != Some(body.len()) || count >= ROOT as usize {
            return Err(LoadError);
        }
        let mut rest = &body[HEADER..];
        let mut take = |n: usize| {
            let (head, tail) = rest.split_at(n);
            rest = tail;
            head
        };
        let column = |raw: &[u8]| -> Vec<u32> {
            raw.as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect()
        };
        let folded_at = column(take(count * 4));
        let original_at = column(take(count * 4));
        let record_entry = column(take(count * 4));
        let entry_parent = column(take(count * 4));
        let folded = take(folded_len).to_vec();
        let original = take(original_len).to_vec();

        check_folded(&folded_at, &folded)?;
        check_starts(&original_at, original.len())?;
        let mut entry_record = vec![NONE; count];
        for (record, entry) in record_entry.iter().enumerate() {
            let slot = entry_record.get_mut(*entry as usize).ok_or(LoadError)?;
            if std::mem::replace(slot, record as u32) != NONE {
                return Err(LoadError);
            }
        }
        if entry_parent
            .iter()
            .any(|p| p & !DIR_BIT != ROOT && (p & !DIR_BIT) as usize >= count)
        {
            return Err(LoadError);
        }
        let mut index = Self {
            folded,
            original,
            folded_at,
            original_at,
            record_entry,
            entry_record,
            entry_parent,
            lookup: HashTable::new(),
            live: count,
        };
        if !index.all_reachable() {
            return Err(LoadError);
        }
        let hash_of = |id: &u32| {
            let name = index.original_name(index.entry_record[*id as usize]);
            hash(index.parent_raw(*id), name)
        };
        let mut lookup = HashTable::with_capacity(count);
        for id in 0..count as u32 {
            lookup.insert_unique(hash_of(&id), id, hash_of);
        }
        index.lookup = lookup;
        Ok(index)
    }
}

/// Débuts croissants et dans les limites, le premier à zéro.
fn check_starts(starts: &[u32], len: usize) -> Result<(), LoadError> {
    let first_ok = starts.first().map_or(len == 0, |s| *s == 0);
    let ordered = starts.is_sorted() && starts.last().is_none_or(|s| *s as usize <= len);
    (first_ok && ordered).then_some(()).ok_or(LoadError)
}

/// En plus : chaque nom replié se termine par son propre octet nul.
fn check_folded(starts: &[u32], folded: &[u8]) -> Result<(), LoadError> {
    check_starts(starts, folded.len())?;
    let ends = starts.iter().skip(1).map(|s| *s as usize);
    let ends = ends.chain((!starts.is_empty()).then_some(folded.len()));
    for (start, end) in starts.iter().zip(ends) {
        if end <= *start as usize || folded[end - 1] != 0 {
            return Err(LoadError);
        }
    }
    Ok(())
}
