//! Demande le module complet : `VOLT_SENSE` désigne le dossier du modèle préparé par
//! `packaging/modele.py`. Sans lui, l'essai ne vérifie rien et le dit.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use volt_core::sense::{read_hello, read_vectors, write_texts};

#[test]
fn close_ideas_have_close_vectors() {
    let Some(model) = std::env::var_os("VOLT_SENSE").map(PathBuf::from) else {
        println!("VOLT_SENSE absent : modèle non essayé");
        return;
    };
    let dir = tempfile();
    let exe = dir.join("volt-sense.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_volt-sense"), &exe).unwrap();
    for file in ["model.onnx", "tokenizer.json"] {
        std::fs::copy(model.join(file), dir.join(file)).unwrap();
    }
    let mut child = Command::new(&exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let mut input = child.stdin.take().unwrap();
    let hello = read_hello(&mut out).unwrap();
    let texts = [
        "comment planter des tomates",
        "Au printemps, repiquez les plants au potager, puis arrosez au pied.",
        "Déclaration annuelle au fisc : reportez le montant net imposable.",
        &"mot ".repeat(2_000),
    ];
    write_texts(&mut input, &texts).unwrap();
    let v = read_vectors(&mut out, hello.dimension).unwrap();
    assert_eq!(v.len(), texts.len());
    let near = |a: &[f32], b: &[f32]| {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        dot(a, b) / (dot(a, a) * dot(b, b)).sqrt()
    };
    let (garden, tax) = (near(&v[0], &v[1]), near(&v[0], &v[2]));
    assert!(garden > tax + 0.05, "{garden} {tax}");
    drop(input);
    assert!(child.wait().unwrap().success());
    std::fs::remove_dir_all(dir).unwrap();
}

fn tempfile() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("volt-sense-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
