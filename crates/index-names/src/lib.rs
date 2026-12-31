//! Index des noms de fichiers : compact, modifiable, interrogé par balayage.
//!
//! Les noms repliés (minuscules, sans accents) sont contigus dans un seul bloc,
//! séparés par un octet nul. Une recherche parcourt ce bloc en parallèle.
//!
//! Une *entrée* (fichier ou dossier) a un identifiant stable. Son nom est un
//! *enregistrement* ; renommer ajoute un enregistrement et abandonne l'ancien.
#![forbid(unsafe_code)]

pub mod scan;
mod search;
mod store;
pub mod volume;

pub use search::Hit;
pub use store::LoadError;

use hashbrown::HashTable;
use std::collections::HashMap;
use xxhash_rust::xxh3::xxh3_64_with_seed;

pub(crate) const NONE: u32 = u32::MAX;
const DIR_BIT: u32 = 1 << 31;
const ROOT: u32 = DIR_BIT - 1;
const MAX_ENTRIES: usize = (DIR_BIT - 2) as usize;
/// Garde-fou contre une boucle de parents dans un index altéré.
const MAX_DEPTH: usize = 1024;
/// Séparateur des chemins du système. Sous Linux, `\` est permis dans un nom.
const SEPARATOR: u8 = std::path::MAIN_SEPARATOR as u8;

pub type Id = u32;

#[derive(Default)]
pub struct NameIndex {
    /// Noms repliés, chacun suivi de `\0`.
    folded: Vec<u8>,
    /// Noms d'origine en WTF-8, bout à bout.
    original: Vec<u8>,
    /// Début de chaque enregistrement dans `folded` et `original`.
    folded_at: Vec<u32>,
    original_at: Vec<u32>,
    /// Entrée de chaque enregistrement, ou `NONE` s'il est abandonné.
    record_entry: Vec<u32>,
    /// Enregistrement de chaque entrée, ou `NONE` si elle est supprimée.
    entry_record: Vec<u32>,
    /// Parent de chaque entrée ; le bit fort indique un dossier.
    entry_parent: Vec<u32>,
    /// (parent, nom) → entrée, pour appliquer les modifications du disque.
    lookup: HashTable<u32>,
    live: usize,
}

/// Agrandit par trente-deuxièmes. Par défaut, un `Vec` double : un seul fichier créé après
/// le chargement d'un gros index en doublerait la mémoire.
fn make_room<T>(v: &mut Vec<T>, extra: usize) {
    if v.capacity() - v.len() < extra {
        v.reserve_exact(extra.max(v.len() / 32).max(1024));
    }
}

fn hash(parent: u32, name: &[u8]) -> u64 {
    xxh3_64_with_seed(name, u64::from(parent))
}

#[derive(Debug, PartialEq, Eq)]
pub struct IndexFull;

impl std::fmt::Display for IndexFull {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("index plein")
    }
}

impl std::error::Error for IndexFull {}

impl NameIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Prévoit la place de près de deux millions de noms dans la table de recherche, en
    /// 10 Mo : l'agrandir en route bloquerait les recherches jusqu'à 0,4 s.
    pub fn expect_many(&mut self) {
        const MANY: usize = (1 << 21) / 8 * 7;
        let Self {
            lookup,
            entry_parent,
            entry_record,
            original_at,
            original,
            ..
        } = self;
        let hasher = |id: &u32| {
            let record = entry_record[*id as usize] as usize;
            let end = original_at
                .get(record + 1)
                .map_or(original.len(), |e| *e as usize);
            let name = &original[original_at[record] as usize..end];
            hash(entry_parent[*id as usize] & !DIR_BIT, name)
        };
        lookup.reserve(MANY.saturating_sub(lookup.len()), hasher);
    }

    /// Nombre d'entrées présentes.
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Ajoute une entrée, ou renvoie celle qui existe déjà. `parent` vaut `None`
    /// pour un disque (« C: »).
    pub fn insert(&mut self, parent: Option<Id>, name: &[u8], dir: bool) -> Result<Id, IndexFull> {
        let parent = parent.unwrap_or(ROOT);
        if let Some(id) = self.find_raw(parent, name) {
            let i = id as usize;
            self.entry_parent[i] = parent | if dir { DIR_BIT } else { 0 };
            return Ok(id);
        }
        if self.entry_parent.len() >= MAX_ENTRIES {
            return Err(IndexFull);
        }
        let id = self.entry_parent.len() as u32;
        let record = self.push_record(name, id)?;
        make_room(&mut self.entry_record, 1);
        make_room(&mut self.entry_parent, 1);
        self.entry_record.push(record);
        self.entry_parent
            .push(parent | if dir { DIR_BIT } else { 0 });
        self.link(id, parent, name);
        self.live += 1;
        Ok(id)
    }

    pub fn find(&self, parent: Option<Id>, name: &[u8]) -> Option<Id> {
        self.find_raw(parent.unwrap_or(ROOT), name)
    }

    /// Cherche une entrée par son chemin complet.
    pub fn find_path(&self, path: &[u8]) -> Option<Id> {
        let mut at = None;
        for part in path.split(|b| *b == SEPARATOR).filter(|p| !p.is_empty()) {
            at = Some(self.find(at, part)?);
        }
        at
    }

    /// Noms des disques connus.
    pub fn roots(&self) -> Vec<Vec<u8>> {
        let is_root = |(_, parent): &(usize, &u32)| **parent & !DIR_BIT == ROOT;
        let roots = self.entry_parent.iter().enumerate().filter(is_root);
        roots
            .filter_map(|(at, _)| self.name(at as Id).map(<[u8]>::to_vec))
            .collect()
    }

    /// Retire une entrée. Le contenu d'un dossier retiré devient introuvable.
    pub fn remove(&mut self, id: Id) {
        if !self.exists(id) {
            return;
        }
        self.unlink(id);
        let record = std::mem::replace(&mut self.entry_record[id as usize], NONE);
        self.record_entry[record as usize] = NONE;
        self.live -= 1;
    }

    /// Retire une entrée et tout ce qu'elle contient.
    pub fn remove_tree(&mut self, id: Id) {
        self.remove(id);
        for orphan in self.orphans(&[id]) {
            self.remove(orphan);
        }
    }

    /// Entrées devenues introuvables parce que l'un de ces dossiers a été retiré. À
    /// chercher une fois pour plusieurs retraits : l'index est parcouru en entier.
    pub fn orphans(&self, removed: &[Id]) -> Vec<Id> {
        let mut gone = vec![0u64; self.entry_parent.len().div_ceil(64)];
        for id in removed {
            if let Some(bits) = gone.get_mut(*id as usize / 64) {
                *bits |= 1 << (id % 64);
            }
        }
        let was_inside = |(at, parent): (usize, &u32)| {
            let parent = parent & !DIR_BIT;
            let bits = gone.get(parent as usize / 64).copied().unwrap_or(0);
            bits & (1 << (parent % 64)) != 0 && self.entry_record[at] != NONE
        };
        // Souvent, le dossier était vide.
        if !self.entry_parent.iter().enumerate().any(was_inside) {
            return Vec::new();
        }
        // Chaque entrée n'est classée qu'une fois : remonter s'arrête à la première
        // déjà connue.
        #[derive(Clone, Copy, PartialEq)]
        enum Place {
            Unknown,
            Found,
            Lost,
        }
        let mut places = vec![Place::Unknown; self.entry_parent.len()];
        let mut chain = Vec::new();
        let mut out = Vec::new();
        for entry in 0..self.entry_parent.len() as u32 {
            let mut at = entry;
            let place = loop {
                if at == ROOT {
                    break Place::Found;
                }
                if chain.len() >= MAX_DEPTH || !self.exists(at) {
                    break Place::Lost;
                }
                match places[at as usize] {
                    Place::Unknown => {
                        chain.push(at);
                        at = self.parent_raw(at);
                    }
                    known => break known,
                }
            };
            for at in chain.drain(..) {
                places[at as usize] = place;
                if place == Place::Lost {
                    out.push(at);
                }
            }
        }
        out
    }

    /// Contenu direct de chacun de ces dossiers : nom, et vrai si c'est un dossier.
    /// Ceux qui sont inconnus de l'index sont absents du résultat.
    pub fn contents(&self, dirs: &[&[u8]]) -> HashMap<Vec<u8>, HashMap<Vec<u8>, bool>> {
        let ids: HashMap<Id, &[u8]> = dirs
            .iter()
            .filter_map(|path| Some((self.find_path(path)?, *path)))
            .filter(|(id, _)| self.is_dir(*id))
            .collect();
        let mut out: HashMap<_, HashMap<_, _>> = ids
            .values()
            .map(|path| (path.to_vec(), HashMap::new()))
            .collect();
        for (at, parent) in self.entry_parent.iter().enumerate() {
            let at = at as Id;
            if let Some(path) = ids.get(&(parent & !DIR_BIT))
                && let Some(name) = self.name(at)
                && let Some(inside) = out.get_mut(*path)
            {
                inside.insert(name.to_vec(), self.is_dir(at));
            }
        }
        out
    }

    /// Renomme ou déplace une entrée, avec tout son contenu s'il s'agit d'un
    /// dossier. Une entrée déjà présente à la destination est remplacée.
    pub fn rename(&mut self, id: Id, parent: Option<Id>, name: &[u8]) -> Result<(), IndexFull> {
        let parent = parent.unwrap_or(ROOT);
        if !self.exists(id) || self.is_inside(parent, id) {
            return Ok(());
        }
        if let Some(other) = self.find_raw(parent, name) {
            if other == id {
                return Ok(());
            }
            self.remove(other);
        }
        let record = self.push_record(name, id)?;
        self.unlink(id);
        let i = id as usize;
        let old = std::mem::replace(&mut self.entry_record[i], record);
        self.record_entry[old as usize] = NONE;
        self.entry_parent[i] = parent | (self.entry_parent[i] & DIR_BIT);
        self.link(id, parent, name);
        Ok(())
    }

    pub fn is_dir(&self, id: Id) -> bool {
        self.entry_parent
            .get(id as usize)
            .is_some_and(|p| p & DIR_BIT != 0)
    }

    /// Nom d'origine, en WTF-8.
    pub fn name(&self, id: Id) -> Option<&[u8]> {
        let record = *self.entry_record.get(id as usize)?;
        (record != NONE).then(|| self.original_name(record))
    }

    /// Chemin complet en WTF-8, ou `None` si l'entrée ou un parent est supprimé.
    pub fn path(&self, id: Id) -> Option<Vec<u8>> {
        let mut parts = Vec::new();
        let mut at = id;
        while at != ROOT {
            if parts.len() >= MAX_DEPTH {
                return None;
            }
            parts.push(self.name(at)?);
            at = self.parent_raw(at);
        }
        parts.reverse();
        Some(parts.join(&SEPARATOR))
    }

    /// Vrai quand assez de place est perdue pour justifier `compact`.
    pub fn is_fragmented(&self) -> bool {
        let lost = self.record_entry.len() - self.live;
        lost > 10_000 && lost > self.live / 4
    }

    /// Recopie les seules entrées accessibles. Les identifiants changent.
    pub fn compact(&self) -> Self {
        let mut out = Self::new();
        let mut moved = vec![NONE; self.entry_parent.len()];
        let mut chain = Vec::new();
        for id in 0..self.entry_parent.len() as u32 {
            // Remonte jusqu'à un parent déjà recopié, puis redescend.
            chain.clear();
            let mut at = id;
            while at != ROOT && moved[at as usize] == NONE {
                if self.entry_record[at as usize] == NONE || chain.len() >= MAX_DEPTH {
                    chain.clear();
                    break;
                }
                chain.push(at);
                at = self.parent_raw(at);
            }
            while let Some(next) = chain.pop() {
                let parent = self.parent_raw(next);
                let parent = (parent != ROOT).then(|| moved[parent as usize]);
                let name = self.original_name(self.entry_record[next as usize]);
                // Plus petit que l'original : ne peut pas être plein.
                if let Ok(new) = out.insert(parent, name, self.is_dir(next)) {
                    moved[next as usize] = new;
                }
            }
        }
        out.shrink();
        out
    }

    /// Rend la mémoire réservée en trop, une fois le parcours terminé.
    pub fn shrink(&mut self) {
        self.folded.shrink_to_fit();
        self.original.shrink_to_fit();
        for v in [
            &mut self.folded_at,
            &mut self.original_at,
            &mut self.record_entry,
            &mut self.entry_record,
            &mut self.entry_parent,
        ] {
            v.shrink_to_fit();
        }
    }

    /// Mémoire réservée par l'index, en octets.
    pub fn memory(&self) -> usize {
        self.folded.capacity()
            + self.original.capacity()
            + 4 * (self.folded_at.capacity()
                + self.original_at.capacity()
                + self.record_entry.capacity()
                + self.entry_record.capacity()
                + self.entry_parent.capacity())
            + self.lookup.allocation_size()
    }

    fn exists(&self, id: Id) -> bool {
        self.entry_record
            .get(id as usize)
            .is_some_and(|r| *r != NONE)
    }

    /// Dossier qui contient l'entrée, ou `None` pour un disque.
    fn parent(&self, id: Id) -> Option<Id> {
        Some(self.parent_raw(id)).filter(|p| *p != ROOT)
    }

    fn parent_raw(&self, id: Id) -> u32 {
        self.entry_parent[id as usize] & !DIR_BIT
    }

    /// Vrai si `at` est `ancestor` ou se trouve dessous.
    fn is_inside(&self, mut at: u32, ancestor: Id) -> bool {
        for _ in 0..MAX_DEPTH {
            if at == ancestor {
                return true;
            }
            if at == ROOT {
                return false;
            }
            at = self.parent_raw(at);
        }
        true
    }

    fn is_reachable(&self, id: Id) -> bool {
        let mut at = id;
        for _ in 0..MAX_DEPTH {
            if at == ROOT {
                return true;
            }
            if !self.exists(at) {
                return false;
            }
            at = self.parent_raw(at);
        }
        false
    }

    fn original_name(&self, record: u32) -> &[u8] {
        let r = record as usize;
        let end = self
            .original_at
            .get(r + 1)
            .map_or(self.original.len(), |e| *e as usize);
        &self.original[self.original_at[r] as usize..end]
    }

    /// Nom replié, sans l'octet nul final.
    fn folded_name(&self, record: usize) -> &[u8] {
        &self.folded[self.folded_at[record] as usize..self.folded_end(record) - 1]
    }

    fn folded_end(&self, record: usize) -> usize {
        self.folded_at
            .get(record + 1)
            .map_or(self.folded.len(), |e| *e as usize)
    }

    fn push_record(&mut self, name: &[u8], entry: u32) -> Result<u32, IndexFull> {
        let folded = volt_core::text::fold(&String::from_utf8_lossy(name));
        let limit = u32::MAX as usize;
        if self.record_entry.len() >= MAX_ENTRIES
            || self.folded.len() + folded.len() + 1 > limit
            || self.original.len() + name.len() > limit
        {
            return Err(IndexFull);
        }
        make_room(&mut self.folded, folded.len() + 1);
        make_room(&mut self.original, name.len());
        for v in [
            &mut self.folded_at,
            &mut self.original_at,
            &mut self.record_entry,
        ] {
            make_room(v, 1);
        }
        let record = self.record_entry.len() as u32;
        self.folded_at.push(self.folded.len() as u32);
        self.original_at.push(self.original.len() as u32);
        self.folded
            .extend(folded.bytes().map(|b| if b == 0 { b' ' } else { b }));
        self.folded.push(0);
        self.original.extend_from_slice(name);
        self.record_entry.push(entry);
        Ok(record)
    }

    fn find_raw(&self, parent: u32, name: &[u8]) -> Option<Id> {
        self.lookup
            .find(hash(parent, name), |id| {
                self.parent_raw(*id) == parent
                    && self.original_name(self.entry_record[*id as usize]) == name
            })
            .copied()
    }

    /// L'entrée doit déjà avoir son parent et son enregistrement.
    fn link(&mut self, id: Id, parent: u32, name: &[u8]) {
        let mut lookup = std::mem::take(&mut self.lookup);
        lookup.insert_unique(hash(parent, name), id, |other| {
            hash(
                self.parent_raw(*other),
                self.original_name(self.entry_record[*other as usize]),
            )
        });
        self.lookup = lookup;
    }

    fn unlink(&mut self, id: Id) {
        let name = self.original_name(self.entry_record[id as usize]);
        let h = hash(self.parent_raw(id), name);
        if let Ok(slot) = self.lookup.find_entry(h, |other| *other == id) {
            slot.remove();
        }
    }
}

#[cfg(test)]
mod tests;
