//! Fichier de vecteurs abîmé, ou remplacé par un autre programme.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_index_content::{Model, Vectors};

const MODEL: Model = Model {
    hash: [7; 32],
    dimension: 3,
};

fuzz_target!(|data: &[u8]| {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sens");
    let mut file = b"VOLTVEC1".to_vec();
    file.extend(MODEL.hash);
    file.extend(3u32.to_le_bytes());
    // Un bloc à la somme de contrôle juste, pour atteindre ce qui le lit, puis n'importe quoi.
    let (block, rest) = data.split_at(data.len() / 2);
    file.extend((block.len() as u32).to_le_bytes());
    file.extend(crc32fast::hash(block).to_le_bytes());
    file.extend(block);
    file.extend(rest);
    for content in [&file[..], data] {
        std::fs::write(&path, content).unwrap();
        if let Some(vectors) = Vectors::reopen(&path).unwrap() {
            let query = vec![1.0; vectors.model().dimension];
            vectors.nearest(&query, 5, -1.0, &|_, _| true).unwrap();
            vectors.retain(|path, _| path.len() % 2 == 0).unwrap();
            vectors.nearest(&query, 5, -1.0, &|_, _| true).unwrap();
        }
    }
});
