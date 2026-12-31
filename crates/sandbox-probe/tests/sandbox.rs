//! Vérifie sur Windows que le bac à sable bloque réellement ces actions.
#![cfg(windows)]

use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};
use volt_core::extraction::Kind;
use volt_platform_windows::sandbox::{Extractor, Failure, Limits};

const PROBE: &str = env!("CARGO_BIN_EXE_volt-sandbox-probe");

fn probe(limits: Limits) -> Extractor {
    Extractor::new(Path::new(PROBE), limits).unwrap()
}

fn ask(order: &str) -> Option<String> {
    probe(Limits::default())
        .extract(Kind::Pdf, order.as_bytes())
        .unwrap()
}

#[test]
fn an_innocent_document_is_answered() {
    assert_eq!(ask("echo").as_deref(), Some("oui"));
}

#[test]
fn files_of_the_user_are_out_of_reach() {
    let secret = std::env::temp_dir().join("volt-secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    let secret = secret.to_str().unwrap();
    assert_eq!(ask(&format!("read {secret}")).as_deref(), Some("non"));
    assert_eq!(ask(&format!("write {secret}")).as_deref(), Some("non"));
    let home = std::env::var("USERPROFILE").unwrap();
    assert_eq!(ask(&format!("list {home}")).as_deref(), Some("non"));
    assert_eq!(ask("env USERPROFILE").as_deref(), Some("non"));
    let user = std::env::var("USERNAME").unwrap();
    assert_eq!(ask(&format!("mentions {user}")).as_deref(), Some("non"));
    // Témoin : la recherche dans l'environnement fonctionne.
    assert_eq!(ask("mentions Packages").as_deref(), Some("oui"));
    assert_eq!(std::fs::read_to_string(secret).unwrap(), "secret");
}

#[test]
fn network_and_processes_are_blocked() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    // Témoin : hors du bac à sable, la connexion fonctionne.
    assert!(std::net::TcpStream::connect(address).is_ok());
    assert_eq!(ask(&format!("connect {address}")).as_deref(), Some("non"));
    assert_eq!(
        ask(r"spawn C:\Windows\System32\whoami.exe").as_deref(),
        Some("non")
    );
}

#[test]
fn runaway_processes_are_killed() {
    let limits = Limits {
        cpu: Duration::from_secs(1),
        time: Duration::from_secs(60),
        memory: 64 << 20,
        background: true,
    };
    let start = Instant::now();
    // Un calcul sans fin est la faute du document.
    assert_eq!(probe(limits).extract(Kind::Pdf, b"burn"), Ok(None));
    assert!(start.elapsed() < Duration::from_secs(30));
    assert_eq!(probe(limits).extract(Kind::Pdf, b"memory"), Ok(None));
    assert_eq!(probe(limits).extract(Kind::Pdf, b"crash"), Ok(None));
    // Un processus qui attend sans calculer : la machine est peut-être en cause.
    let short = Limits {
        time: Duration::from_secs(2),
        ..limits
    };
    let start = Instant::now();
    let answer = probe(short).extract(Kind::Pdf, b"hang");
    assert_eq!(answer, Err(Failure::TimedOut));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_program_that_ignores_its_input_does_not_block() {
    // Ordre suivi de 32 Mo : bien plus que la capacité du tube.
    let mut order = b"crash ".to_vec();
    order.resize(32 << 20, b'x');
    let start = Instant::now();
    assert_eq!(
        probe(Limits::default()).extract(Kind::Pdf, &order),
        Ok(None)
    );
    assert!(start.elapsed() < Duration::from_secs(15));
}
