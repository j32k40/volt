# Compiler Volt

## Sous Windows

Il faut [Rust](https://rustup.rs) et les « Outils de génération C++ » de Visual
Studio. La version de Rust est choisie par `rust-toolchain.toml`.

```powershell
cargo build --release --workspace
```

Les trois programmes sont dans `target\release`. Ils doivent rester ensemble.

Pour créer aussi l'installateur et l'archive portable dans `target\dist`, avec
[Inno Setup 6](https://jrsoftware.org/isinfo.php) :

```powershell
cargo install cargo-about --locked
packaging\build.ps1
```

## Tests

```powershell
cargo test --workspace
```

Le test de bout en bout pilote le clavier : ne touchez à rien pendant qu'il tourne.

Deux essais modifient la machine et sont réservés à une machine jetable :

- `cargo test -p volt-service --test service -- --ignored`, qui installe le
  service et crée un compte ;
- `packaging\test.ps1`, qui installe puis désinstalle Volt.

## Sous Linux

Le cœur se teste directement, et le code Windows se vérifie sans être exécuté :

```bash
rustup target add x86_64-pc-windows-msvc
cargo test --workspace
cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```

Il faut `llvm-rc` pour les ressources Windows (paquet `llvm`).

## Fuzzing

```bash
cargo +nightly fuzz run protocols   # ou journal, names_file, query, office
```

## Mesures

```bash
cargo run --release -p volt-bench -- names     # un million de noms
cargo run --release -p volt-bench -- content   # dix mille documents
```

`packaging\measure.ps1` mesure la mémoire et le processeur de Volt au repos.
