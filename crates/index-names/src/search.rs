//! Recherche par balayage parallèle du bloc de noms repliés.

use crate::{Id, NONE, NameIndex};
use memchr::memmem::Finder;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicU32, Ordering};

/// Assez petit pour qu'une annulation prenne effet en bien moins d'une
/// milliseconde.
const CHUNK: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    pub score: u32,
    pub id: Id,
}

impl NameIndex {
    /// Les `limit` meilleurs noms contenant tous les mots de `query`, du meilleur
    /// au moins bon. `None` si `cancelled` est devenu vrai en cours de route.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Vec<Hit>> {
        // L'octet nul sépare les noms : il ne doit jamais faire partie d'un mot.
        let folded = volt_core::text::fold(query).replace('\0', " ");
        let mut words: Vec<&str> = folded.split_whitespace().collect();
        if words.is_empty() || limit == 0 {
            return Some(Vec::new());
        }
        let whole = words.join(" ");
        // Le mot le plus long est le plus sélectif : il guide le balayage.
        words.sort_by_key(|w| Reverse(w.len()));
        let first = Finder::new(words[0]);
        let others: Vec<Finder> = words[1..].iter().map(Finder::new).collect();
        let beginning = format!("\0{whole}");
        let scan = Scan {
            index: self,
            beginning: Finder::new(&beginning),
            floor: AtomicU32::new(0),
            whole: whole.as_bytes(),
            first,
            others,
            limit,
        };

        let records = self.record_entry.len();
        let parts: Vec<Option<Vec<Hit>>> = (0..records.div_ceil(CHUNK))
            .into_par_iter()
            .map(|n| (!cancelled()).then(|| scan.chunk(n * CHUNK, ((n + 1) * CHUNK).min(records))))
            .collect();
        let mut hits = Vec::new();
        for part in parts {
            hits.extend(part?);
        }
        hits.sort_unstable_by_key(|h| (Reverse(h.score), h.id));
        hits.truncate(limit);
        Some(hits)
    }
}

struct Scan<'a> {
    index: &'a NameIndex,
    whole: &'a [u8],
    /// Un nom qui commence par toute la saisie, avec le séparateur qui le précède.
    beginning: Finder<'a>,
    /// Score que `limit` noms atteignent déjà : en dessous, aucun ne sera gardé.
    floor: AtomicU32,
    first: Finder<'a>,
    others: Vec<Finder<'a>>,
    limit: usize,
}

impl Scan<'_> {
    /// Cherche dans les enregistrements `from..to`.
    fn chunk(&self, from: usize, to: usize) -> Vec<Hit> {
        let ix = self.index;
        let end = ix.folded_end(to - 1);
        let mut best: BinaryHeap<Reverse<(u32, Reverse<Id>)>> = BinaryHeap::new();
        let mut record = from;
        let mut pos = ix.folded_at[from] as usize;
        loop {
            // Assez de noms commencent par la saisie : ne chercher que ceux-là évite de
            // s'arrêter sur presque chaque nom pour une seule lettre.
            let floor = self.floor.load(Ordering::Relaxed);
            let found = if floor >= BEGINS && pos > 0 {
                self.beginning.find(&ix.folded[pos - 1..end])
            } else {
                self.first.find(&ix.folded[pos..end])
            };
            let Some(found) = found else { break };
            let at = pos + found;
            record = self.record_at(record, to, at);
            pos = ix.folded_end(record);
            let id = ix.record_entry[record];
            let name = ix.folded_name(record);
            if id != NONE && self.others.iter().all(|f| f.find(name).is_some()) {
                let start = at - ix.folded_at[record] as usize;
                let key = (score(name, self.whole, start), Reverse(id));
                let full = best.len() == self.limit;
                // Remonter les parents coûte cher : seulement pour un candidat
                // qui entrerait vraiment dans la liste.
                if key.0 >= floor
                    && (!full || best.peek().is_some_and(|w| key > w.0))
                    && ix.is_reachable(id)
                {
                    if full {
                        best.pop();
                    }
                    best.push(Reverse(key));
                    if best.len() == self.limit
                        && let Some(Reverse(worst)) = best.peek()
                    {
                        self.floor.fetch_max(worst.0, Ordering::Relaxed);
                    }
                }
            }
            if pos >= end {
                break;
            }
        }
        best.into_iter()
            .map(|Reverse((score, Reverse(id)))| Hit { score, id })
            .collect()
    }

    /// Enregistrement contenant l'octet `at`, en repartant de `from`.
    fn record_at(&self, from: usize, to: usize, at: usize) -> usize {
        let starts = &self.index.folded_at[..to];
        let (mut low, mut step) = (from, 1);
        while low + step < to && starts[low + step] as usize <= at {
            low += step;
            step *= 2;
        }
        let high = (low + step).min(to);
        low + starts[low..high].partition_point(|s| *s as usize <= at) - 1
    }
}

/// Plus petit score possible d'un nom qui commence par la saisie.
const BEGINS: u32 = 3000;

/// Nom exact, puis début de nom, puis début de mot, puis reste ; à égalité, le
/// nom le plus court d'abord.
fn score(name: &[u8], whole: &[u8], at: usize) -> u32 {
    let stem = name.iter().rposition(|b| *b == b'.').unwrap_or(name.len());
    let class = if name == whole {
        5
    } else if &name[..stem] == whole {
        4
    } else if name.starts_with(whole) {
        3
    } else if at == 0 || !name[at - 1].is_ascii_alphanumeric() {
        2
    } else {
        1
    };
    class * 1000 + 999 - name.len().min(999) as u32
}
