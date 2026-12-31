use super::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

/// Chemin écrit avec `\`, converti vers le séparateur du système.
fn native(path: &str) -> Vec<u8> {
    path.replace('\\', std::path::MAIN_SEPARATOR_STR)
        .into_bytes()
}

fn sample() -> (NameIndex, Id, Id) {
    let mut ix = NameIndex::new();
    let c = ix.insert(None, b"C:", true).unwrap();
    let docs = ix.insert(Some(c), b"Documents", true).unwrap();
    for name in [
        "Rapport 2024.docx",
        "rapport.txt",
        "Été à Lyon.jpg",
        "monrapport.pdf",
    ] {
        ix.insert(Some(docs), name.as_bytes(), false).unwrap();
    }
    (ix, c, docs)
}

fn names(ix: &NameIndex, q: &str) -> Vec<String> {
    ix.search(q, 10, &|| false)
        .unwrap()
        .iter()
        .map(|h| String::from_utf8(ix.name(h.id).unwrap().to_vec()).unwrap())
        .collect()
}

#[test]
fn ranks_and_ignores_case_and_accents() {
    let (ix, ..) = sample();
    assert_eq!(
        names(&ix, "RAPPORT"),
        ["rapport.txt", "Rapport 2024.docx", "monrapport.pdf"]
    );
    assert_eq!(names(&ix, "ete lyon"), ["Été à Lyon.jpg"]);
    assert_eq!(names(&ix, "2024 rapport"), ["Rapport 2024.docx"]);
    assert!(names(&ix, "absent").is_empty());
    assert!(names(&ix, "  ").is_empty());
}

#[test]
fn a_match_never_spans_two_names() {
    let mut ix = NameIndex::new();
    ix.insert(None, b"ab", false).unwrap();
    ix.insert(None, b"cd", false).unwrap();
    assert!(names(&ix, "bc").is_empty());
    assert!(names(&ix, "b\0c").is_empty());
}

#[test]
fn renaming_a_folder_moves_its_content() {
    let (mut ix, c, docs) = sample();
    ix.rename(docs, Some(c), b"Archives").unwrap();
    assert!(names(&ix, "documents").is_empty());
    let id = ix.find_path(&native(r"C:\Archives\rapport.txt")).unwrap();
    assert_eq!(ix.path(id).unwrap(), native(r"C:\Archives\rapport.txt"));
}

#[test]
fn removing_a_folder_hides_its_content() {
    let (mut ix, c, docs) = sample();
    ix.remove(docs);
    assert!(names(&ix, "rapport").is_empty());
    assert_eq!(ix.find_path(&native(r"C:\Documents")), None);
    let again = ix.insert(Some(c), b"Documents", true).unwrap();
    assert!(ix.find(Some(again), b"rapport.txt").is_none());
    assert_eq!(ix.compact().len(), 2);
}

#[test]
fn a_folder_cannot_move_into_itself() {
    let (mut ix, _, docs) = sample();
    let sub = ix.insert(Some(docs), b"sub", true).unwrap();
    ix.rename(docs, Some(sub), b"x").unwrap();
    assert_eq!(ix.path(sub).unwrap(), native(r"C:\Documents\sub"));
}

#[test]
fn cancellation_returns_nothing() {
    let (ix, ..) = sample();
    assert_eq!(ix.search("rapport", 10, &|| true), None);
}

#[test]
fn lone_surrogate_name_survives_disk() {
    let mut ix = NameIndex::new();
    let odd = volt_core::wtf8::from_wide(&[0x61, 0xD800, 0x62]);
    ix.insert(None, &odd, false).unwrap();
    let mut file = Vec::new();
    ix.save(&mut file).unwrap();
    let back = NameIndex::load(&file).unwrap();
    assert_eq!(back.path(0).unwrap(), odd);
}

#[test]
fn every_truncation_and_flipped_byte_is_detected() {
    let (ix, ..) = sample();
    let mut file = Vec::new();
    ix.save(&mut file).unwrap();
    assert!(NameIndex::load(&file).is_ok());
    for n in 0..file.len() {
        assert_eq!(NameIndex::load(&file[..n]).err(), Some(LoadError));
        file[n] ^= 0x40;
        assert_eq!(NameIndex::load(&file).err(), Some(LoadError));
        file[n] ^= 0x40;
    }
}

#[derive(Clone, Debug)]
enum Op {
    Insert(usize, String, bool),
    Remove(usize),
    Rename(usize, usize, String),
}

fn op() -> impl Strategy<Value = Op> {
    let name = "[a-cA-CéÉ]{1,3}";
    prop_oneof![
        4 => (any::<usize>(), name, any::<bool>()).prop_map(|(p, n, d)| Op::Insert(p, n, d)),
        1 => any::<usize>().prop_map(Op::Remove),
        2 => (any::<usize>(), any::<usize>(), name).prop_map(|(i, p, n)| Op::Rename(i, p, n)),
    ]
}

proptest! {
    /// L'index se comporte comme un simple dictionnaire de chemins.
    #[test]
    fn behaves_like_a_plain_map(ops in prop::collection::vec(op(), 1..60)) {
        let mut ix = NameIndex::new();
        let mut model: BTreeMap<String, bool> = BTreeMap::new();
        ix.insert(None, b"C:", true).unwrap();
        model.insert("C:".into(), true);
        let pick = |m: &BTreeMap<String, bool>, n: usize, dirs: bool| {
            let keys: Vec<_> = m.iter().filter(|(_, d)| **d || !dirs).map(|(k, _)| k.clone()).collect();
            keys[n % keys.len()].clone()
        };
        let drop_tree = |m: &mut BTreeMap<String, bool>, path: &str| {
            let inside = format!("{path}\\");
            m.retain(|k, _| k != path && !k.starts_with(&inside));
        };
        for op in ops {
            match op {
                Op::Insert(p, name, dir) => {
                    let parent = pick(&model, p, true);
                    let path = format!("{parent}\\{name}");
                    if let std::collections::btree_map::Entry::Vacant(slot) = model.entry(path) {
                        let id = ix.find_path(&native(&parent));
                        ix.insert(id, name.as_bytes(), dir).unwrap();
                        slot.insert(dir);
                    }
                }
                Op::Remove(n) => {
                    let path = pick(&model, n, false);
                    if path != "C:" {
                        ix.remove(ix.find_path(&native(&path)).unwrap());
                        drop_tree(&mut model, &path);
                    }
                }
                Op::Rename(n, p, name) => {
                    let from = pick(&model, n, false);
                    let parent = pick(&model, p, true);
                    let to = format!("{parent}\\{name}");
                    let inside = parent == from || parent.starts_with(&format!("{from}\\"));
                    // Remplacer un de ses propres parents est impossible sur disque.
                    let over_parent = from.starts_with(&format!("{to}\\"));
                    if from == "C:" || inside || over_parent || from == to {
                        continue;
                    }
                    let id = ix.find_path(&native(&from)).unwrap();
                    ix.rename(id, ix.find_path(&native(&parent)), name.as_bytes()).unwrap();
                    drop_tree(&mut model, &to);
                    let old = format!("{from}\\");
                    model = model.into_iter().map(|(k, d)| {
                        if k == from { (to.clone(), d) }
                        else if let Some(r) = k.strip_prefix(&old) { (format!("{to}\\{r}"), d) }
                        else { (k, d) }
                    }).collect();
                }
            }
        }
        let mut file = Vec::new();
        ix.save(&mut file).unwrap();
        for ix in [&ix, &ix.compact(), &NameIndex::load(&file).unwrap()] {
            for (path, dir) in &model {
                let id = ix.find_path(&native(path));
                prop_assert!(id.is_some(), "{path}");
                prop_assert_eq!(ix.is_dir(id.unwrap()), *dir);
            }
            for q in ["a", "e", "bc", "c:"] {
                let mut got: Vec<_> = ix.search(q, 1000, &|| false).unwrap().iter()
                    .map(|h| String::from_utf8(ix.path(h.id).unwrap()).unwrap().replace('/', "\\")).collect();
                got.sort();
                let want: Vec<_> = model.keys()
                    .filter(|k| volt_core::text::fold(k.rsplit('\\').next().unwrap()).contains(q))
                    .cloned().collect();
                prop_assert_eq!(got, want);
            }
        }
    }
}

#[test]
fn one_more_file_does_not_double_the_memory() {
    let mut index = NameIndex::new();
    let root = index.insert(None, b"C:", true).unwrap();
    for n in 0..100_000 {
        index
            .insert(Some(root), format!("fichier-{n}.txt").as_bytes(), false)
            .unwrap();
    }
    let mut file = Vec::new();
    index.save(&mut file).unwrap();
    let mut index = NameIndex::load(&file).unwrap();
    let before = index.memory();
    index.insert(Some(root), b"un-de-plus.txt", false).unwrap();
    assert!(
        index.memory() < before * 5 / 4,
        "{before} puis {} octets",
        index.memory()
    );
}

#[test]
fn removing_a_tree_leaves_nothing_behind() {
    let mut index = NameIndex::new();
    let root = index.insert(None, b"C:", true).unwrap();
    let a = index.insert(Some(root), b"a", true).unwrap();
    let b = index.insert(Some(a), b"b", true).unwrap();
    let kept = index.insert(Some(root), b"reste", true).unwrap();
    index.insert(Some(b), b"dessous.txt", false).unwrap();
    // Créé avant son parent actuel : l'ordre des identifiants n'y change rien.
    let moved = index.insert(Some(kept), b"venu.txt", false).unwrap();
    index.rename(moved, Some(b), b"venu.txt").unwrap();
    index.remove_tree(a);
    assert_eq!(index.len(), 2);
    assert!(index.path(kept).is_some());
    // Un dossier vide, ou déjà retiré.
    index.remove_tree(kept);
    index.remove_tree(kept);
    assert_eq!(index.len(), 1);
}

/// Le raccourci pris quand assez de noms commencent par la saisie ne change aucun
/// résultat : même liste qu'un classement complet.
#[test]
fn the_best_names_are_the_same_as_with_a_full_ranking() {
    let mut index = NameIndex::new();
    let root = index.insert(None, b"C:", true).unwrap();
    let words = [
        "e", "Été", "rapport", "photo e", "main.rs", "xe", "budget", "a e",
    ];
    for n in 0..60_000usize {
        let (a, b) = (words[n % 8], words[n / 8 % 8]);
        let name = format!("{a}{b}-{}", n * 7919 % 60_000);
        index.insert(Some(root), name.as_bytes(), false).unwrap();
    }
    for query in [
        "e", "r", "x", "rapport", "photo e", "e a", "main.rs", "zz", "7",
    ] {
        let everything = index.search(query, usize::MAX >> 1, &|| false).unwrap();
        for limit in [1, 50, 1_000] {
            let best = index.search(query, limit, &|| false).unwrap();
            let expected = &everything[..limit.min(everything.len())];
            assert_eq!(best, expected, "{query} {limit}");
        }
    }
}
