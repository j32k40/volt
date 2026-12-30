//! Arborescence synthétique, proche d'un disque réel par la longueur des noms.

use volt_index_names::NameIndex;

const WORDS: &[&str] = &[
    "rapport",
    "facture",
    "photo",
    "vacances",
    "projet",
    "config",
    "main",
    "index",
    "module",
    "données",
    "réunion",
    "budget",
    "client",
    "contrat",
    "notes",
    "image",
    "video",
    "backup",
    "système",
    "driver",
    "service",
    "runtime",
    "library",
    "package",
    "test",
    "readme",
    "icon",
    "theme",
    "locale",
    "français",
    "windows",
    "update",
    "cache",
    "session",
    "profile",
    "export",
];
const EXTENSIONS: &[&str] = &[
    "txt", "docx", "pdf", "jpg", "png", "dll", "exe", "json", "rs", "js", "xml", "md", "log", "dat",
];

/// Xorshift : suffisant pour des données d'essai, et sans dépendance.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

pub fn names(count: usize) -> NameIndex {
    let mut rng = Rng(0x5EED_7017);
    let mut index = NameIndex::new();
    let mut dirs = vec![index.insert(None, b"C:", true).expect("premier nom")];
    while index.len() < count {
        let parent = dirs[rng.below(dirs.len())];
        let mut name = String::from(WORDS[rng.below(WORDS.len())]);
        if rng.below(3) > 0 {
            name.push(['_', '-', ' '][rng.below(3)]);
            name.push_str(WORDS[rng.below(WORDS.len())]);
        }
        if rng.below(2) == 0 {
            name = name.replacen(char::is_alphabetic, &name[..1].to_uppercase(), 1);
        }
        name.push_str(&format!(" {}", rng.below(100_000)));
        let dir = rng.below(10) == 0;
        if !dir {
            name.push('.');
            name.push_str(EXTENSIONS[rng.below(EXTENSIONS.len())]);
        }
        let id = index
            .insert(Some(parent), name.as_bytes(), dir)
            .expect("index non plein");
        if dir {
            dirs.push(id);
        }
    }
    index.shrink();
    index
}
