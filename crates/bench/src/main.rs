//! Mesures reproductibles : mêmes données à chaque exécution (graine fixe).
//!
//! `volt-bench names [nombre]` ou `volt-bench content [nombre]`
//!
//! `count <names.idx>` donne le nombre de noms d'un index enregistré par Volt.
#![forbid(unsafe_code)]

mod data;

use std::path::Path;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("names") => {
            let count = args
                .get(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(1_000_000);
            names(count);
        }
        Some("content") => {
            let count = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(10_000);
            content(count);
        }
        Some("count") if args.len() == 2 => {
            let bytes = std::fs::read(&args[1]).expect("index lisible");
            let index = volt_index_names::NameIndex::load(&bytes).expect("index valide");
            println!("{}", index.len());
        }
        _ => {
            eprintln!("usage : volt-bench names|content [nombre], count <index>");
            std::process::exit(2);
        }
    }
}

fn report_line(label: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |p: usize| times[(times.len() * p / 100).min(times.len() - 1)].as_secs_f64() * 1e3;
    println!(
        "{label} : p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms ({} mesures)",
        at(50),
        at(95),
        at(100),
        times.len()
    );
}

/// Chaque préfixe de chaque requête est mesuré, comme pendant la frappe.
fn names(count: usize) {
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    println!(
        "{} {}, {cores} cœurs logiques",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let start = Instant::now();
    let index = data::names(count);
    println!(
        "{} noms, construits en {:.2} s, index de {:.1} Mo",
        index.len(),
        start.elapsed().as_secs_f64(),
        index.memory() as f64 / 1e6
    );

    let mut file = Vec::new();
    index.save(&mut file).expect("écriture en mémoire");
    let start = Instant::now();
    let mut index = volt_index_names::NameIndex::load(&file).expect("index relu");
    println!(
        "fichier de {:.1} Mo, relu en {:.0} ms, index de {:.1} Mo",
        file.len() as f64 / 1e6,
        start.elapsed().as_secs_f64() * 1e3,
        index.memory() as f64 / 1e6
    );
    index
        .insert(None, b"un-de-plus", true)
        .expect("place pour un nom");
    println!(
        "un nom de plus : index de {:.1} Mo",
        index.memory() as f64 / 1e6
    );

    let mut times = Vec::new();
    for _ in 0..10 {
        for query in [
            "rapport 2024",
            "facture",
            "config.json",
            "e",
            "photo vacances",
            "zzzz",
            "main.rs",
        ] {
            for end in (1..=query.len()).filter(|n| query.is_char_boundary(*n)) {
                let start = Instant::now();
                std::hint::black_box(index.search(&query[..end], 50, &|| false));
                times.push(start.elapsed());
            }
        }
    }
    report_line("frappe → résultats", times);

    // La première lettre est la plus lente : presque tous les noms la contiennent.
    let mut times = Vec::new();
    for _ in 0..20 {
        for query in ["e", "t", "s", "a", "r"] {
            let start = Instant::now();
            std::hint::black_box(index.search(query, 50, &|| false));
            times.push(start.elapsed());
        }
    }
    report_line("première lettre → résultats", times);
}

fn content(count: usize) {
    let dir = tempfile::tempdir().expect("dossier temporaire");
    let docs = dir.path().join("docs");
    let bytes = data::documents(&docs, count).expect("documents écrits");
    let index = volt_index_content::ContentIndex::open(&dir.path().join("index")).expect("index");
    let start = Instant::now();
    let scope = volt_index_content::Scope {
        folders: &[docs],
        skip: Path::new(""),
        images: volt_index_content::Images::Read,
        clean: false,
    };
    let report =
        volt_index_content::sync(&index, scope, &|_, _| Ok(None), &|_| true).expect("indexation");
    println!(
        "{} documents ({:.1} Mo), indexés en {:.1} s",
        report.indexed,
        bytes as f64 / 1e6,
        start.elapsed().as_secs_f64()
    );
    drop(index);
    let start = Instant::now();
    let index = volt_index_content::ContentIndex::open(&dir.path().join("index")).expect("index");
    println!(
        "index rouvert et vérifié en {:.0} ms",
        start.elapsed().as_secs_f64() * 1e3
    );

    let mut times = Vec::new();
    for _ in 0..10 {
        for query in [
            "rapport budget",
            "données client",
            "zzzz",
            "module système",
            "re",
        ] {
            for end in (1..=query.len()).filter(|n| query.is_char_boundary(*n)) {
                let start = Instant::now();
                std::hint::black_box(index.search(&query[..end], 20).expect("recherche"));
                times.push(start.elapsed());
            }
        }
    }
    report_line("recherche de contenu", times);

    // Des dizaines de milliers de mots différents commencent par « mot ».
    let mut times = Vec::new();
    for _ in 0..20 {
        for query in ["mot", "rapport mot"] {
            let start = Instant::now();
            std::hint::black_box(index.search(query, 20).expect("recherche"));
            times.push(start.elapsed());
        }
    }
    report_line("contenu, début de mot très courant", times);
}
