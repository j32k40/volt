//! Fichier d'index forgé, avec une somme de contrôle juste : seules les
//! vérifications de structure protègent alors.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_index_names::NameIndex;
use xxhash_rust::xxh3::xxh3_64;

fuzz_target!(|data: &[u8]| {
    let Some((size, rest)) = data.split_first() else {
        return;
    };
    // En-tête plausible une fois sur deux, pour atteindre la suite.
    let mut file = b"VOLTNIX\x01".to_vec();
    if size & 1 == 0 {
        let count = usize::from(size >> 1).min(rest.len() / 16);
        let names = rest.len() - count * 16;
        for n in [count, names / 2, names - names / 2] {
            file.extend((n as u64).to_le_bytes());
        }
    }
    file.extend(rest);
    file.extend(xxh3_64(&file).to_le_bytes());
    let Ok(mut index) = NameIndex::load(&file) else {
        return;
    };
    for hit in index.search("a", 100, &|| false).unwrap() {
        index.path(hit.id);
    }
    for id in 0..index.len() as u32 {
        if let Some(path) = index.path(id) {
            index.find_path(&path);
        }
    }
    index.remove(0);
    let _ = index.insert(None, b"C:", true);
    index.compact();
});
