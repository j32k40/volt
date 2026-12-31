//! Essai réel du service, sur une machine jetable : ce test installe un service et
//! crée un compte. Il est donc ignoré par défaut et lancé explicitement en CI, avec
//! des droits d'administrateur.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::RwLock;
use std::time::Instant;
use volt_core::volume::{Position, Reply, Request};
use volt_index_names::scan::Seen;
use volt_index_names::{NameIndex, scan, volume};
use volt_platform_windows::{ntfs, service, testing};

const DIR: &str = r"C:\volt-essai-service";
const ACCOUNT: &str = "volt-essai";

fn system(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{program} {args:?} : {text} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

fn volt_service(verb: &str) {
    system(env!("CARGO_BIN_EXE_volt-service"), &[verb]);
}

/// Remet la machine en état, même si le test échoue.
struct Cleanup;

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = Command::new(env!("CARGO_BIN_EXE_volt-service"))
            .arg("uninstall")
            .status();
        let _ = Command::new("net")
            .args(["user", ACCOUNT, "/delete"])
            .status();
        let _ = fs::remove_dir_all(DIR);
    }
}

fn list() -> (NameIndex, Position) {
    let index = RwLock::new(NameIndex::new());
    let mut seen = Seen::new(&index, Path::new("C:"));
    let mut pipe = service::connect().unwrap();
    Request::List { drive: b'C' }.write(&mut pipe).unwrap();
    let position = volume::list(&index, b'C', &mut pipe, &mut seen).unwrap();
    (index.into_inner().unwrap(), position)
}

/// Dossiers changés, retrouvés avec les droits de l'appelant comme le fait Volt.
fn changes(since: Position) -> std::io::Result<(Vec<PathBuf>, Position)> {
    let mut pipe = service::connect().unwrap();
    Request::Changes { drive: b'C', since }
        .write(&mut pipe)
        .unwrap();
    let (ids, now) = volume::changes(&mut pipe)?;
    let root = ntfs::Root::open(b'C').unwrap();
    // Aucun numéro ne désigne un dossier que l'appelant ne peut pas ouvrir, sauf s'il
    // a été supprimé entre-temps.
    let dirs = ids.into_iter().filter_map(|id| root.folder(id).ok());
    Ok((dirs.collect(), now))
}

fn has(index: &NameIndex, path: &str) -> bool {
    index
        .find_path(format!(r"{DIR}\{path}").as_bytes())
        .is_some()
}

#[test]
#[ignore = "installe un service et crée un compte"]
fn service_lists_only_what_the_client_may_see() {
    let _cleanup = Cleanup;
    let dir = Path::new(DIR);
    let secret = dir.join("secret");
    fs::create_dir_all(secret.join("dessous")).unwrap();
    fs::write(dir.join("visible-été.txt"), "").unwrap();
    fs::write(secret.join("cache.txt"), "").unwrap();
    fs::write(secret.join(r"dessous\cache-aussi.txt"), "").unwrap();
    // S-1-5-32-544 : administrateurs. Le nom du groupe dépend de la langue.
    let secret_text = secret.to_str().unwrap();
    system(
        "icacls",
        &[
            secret_text,
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-32-544:(OI)(CI)F",
        ],
    );
    // Le dossier du dessous est ouvert à tous (S-1-1-0), mais reste inaccessible par
    // un parcours normal : son contenu ne doit pas être révélé non plus.
    let below = secret.join("dessous");
    system(
        "icacls",
        &[below.to_str().unwrap(), "/grant", "*S-1-1-0:(OI)(CI)R"],
    );

    volt_service("install");
    assert!(service::is_installed() && service::running_pid().is_some());
    let installed = Path::new(r"C:\Program Files\Volt Service\volt-service.exe");
    assert!(installed.is_file());
    let privileges = system("sc.exe", &["qprivs", service::NAME]);
    assert!(
        privileges.contains("SeImpersonatePrivilege"),
        "{privileges}"
    );
    assert!(!privileges.contains("SeDebugPrivilege"), "{privileges}");
    assert!(system("sc.exe", &["qsidtype", service::NAME]).contains("RESTRICTED"));
    let config = system("sc.exe", &["qc", service::NAME]);
    assert!(
        config.contains("AUTO_START") && config.contains("LocalSystem"),
        "{config}"
    );

    // En administrateur : tout est visible, et rien ne manque par rapport à un
    // parcours normal du même dossier.
    let start = Instant::now();
    let (index, before) = list();
    println!(
        "MESURE service : {} noms listés en {:.2?}",
        index.len(),
        start.elapsed()
    );
    assert!(has(&index, "visible-été.txt") && has(&index, r"secret\cache.txt"));
    compare_with_a_walk(&index, Path::new(r"C:\Program Files"));

    // Sous un compte ordinaire.
    let password = testing::random_password().unwrap();
    system("net", &["user", ACCOUNT, &password, "/add"]);
    {
        let _user = testing::log_on(ACCOUNT, &password).unwrap();
        assert!(
            fs::read_dir(&secret).is_err(),
            "le compte d'essai a trop de droits"
        );
        let (index, _) = list();
        assert!(has(&index, "visible-été.txt") && has(&index, "secret"));
        for hidden in [
            r"secret\cache.txt",
            r"secret\dessous",
            r"secret\dessous\cache-aussi.txt",
        ] {
            assert!(!has(&index, hidden), "{hidden} révélé");
        }
        assert!(
            index
                .search("cache-aussi", 10, &|| false)
                .unwrap()
                .is_empty()
        );
    }

    // Journal : créations, renommage et suppression depuis la liste.
    fs::write(dir.join("nouveau.txt"), "").unwrap();
    fs::rename(dir.join("nouveau.txt"), dir.join("renommé.txt")).unwrap();
    fs::remove_file(dir.join("visible-été.txt")).unwrap();
    fs::write(secret.join("nouveau-cache.txt"), "").unwrap();
    fs::write(below.join("nouveau-dessous.txt"), "").unwrap();
    let (secret_id, below_id) = (
        testing::file_id(&secret).unwrap(),
        testing::file_id(&below).unwrap(),
    );
    let start = Instant::now();
    let (moved, after) = changes(before).unwrap();
    println!(
        "MESURE service : {} changements lus en {:.2?}",
        moved.len(),
        start.elapsed()
    );
    let has_dir = |list: &[PathBuf], dir: &Path| list.iter().any(|d| d == dir);
    assert!(has_dir(&moved, dir) && has_dir(&moved, &secret) && has_dir(&moved, &below));
    assert!(after.next > before.next && after.journal == before.journal);
    {
        let _user = testing::log_on(ACCOUNT, &password).unwrap();
        let (moved, _) = changes(before).unwrap();
        assert!(has_dir(&moved, dir));
        assert!(!has_dir(&moved, &secret) && !has_dir(&moved, &below));
        // Le service lui-même ne doit rien en dire : même un numéro serait un indice.
        let mut pipe = service::connect().unwrap();
        let ask = Request::Changes {
            drive: b'C',
            since: before,
        };
        ask.write(&mut pipe).unwrap();
        let (ids, _) = volume::changes(&mut pipe).unwrap();
        assert!(!ids.contains(&secret_id) && !ids.contains(&below_id));
    }

    // Un journal inconnu : la liste complète est à refaire.
    assert!(
        changes(Position {
            journal: 1,
            ..after
        })
        .is_err()
    );
    // Un dossier renommé : son parent est à relire.
    fs::rename(&below, secret.join("autre")).unwrap();
    assert!(has_dir(&changes(after).unwrap().0, &secret));

    hostile_messages_do_not_stop_the_service();

    // Une réinstallation remplace le service en marche.
    volt_service("install");
    assert!(service::running_pid().is_some());
    volt_service("uninstall");
    assert!(!service::is_installed());
    assert!(!installed.exists() && !installed.parent().unwrap().exists());
    // Sans service, retirer une seconde fois ne fait rien.
    volt_service("uninstall");
}

fn compare_with_a_walk(index: &NameIndex, root: &Path) {
    let mut walk = NameIndex::new();
    scan::scan(&mut walk, root, 4, &|| ()).unwrap();
    let (mut missing, mut total) = (Vec::new(), 0);
    for hit in walk.search(".dll", usize::MAX, &|| false).unwrap() {
        let path = walk.path(hit.id).unwrap();
        total += 1;
        if index.find_path(&path).is_none() {
            missing.push(String::from_utf8_lossy(&path).into_owned());
        }
    }
    println!(
        "MESURE service : {} noms absents sur {total} (liens physiques)",
        missing.len()
    );
    assert!(total > 100);
    // Seuls des fichiers à plusieurs noms peuvent manquer.
    for path in missing.iter().take(200) {
        let links = system("fsutil", &["hardlink", "list", path]);
        assert!(
            links.lines().filter(|l| !l.trim().is_empty()).count() > 1,
            "{path} absent"
        );
    }
}

fn hostile_messages_do_not_stop_the_service() {
    use std::io::{Read, Write};
    for message in [&[0xFF; 64][..], b"\x02\0\0\0\x01c", b"\x01\0\0\0\x09", b""] {
        let mut pipe = service::connect().unwrap();
        pipe.write_all(message).unwrap();
        if message.is_empty() {
            // Client parti sans rien demander.
            continue;
        }
        let mut answer = Vec::new();
        // Le service ferme la connexion sans rien répondre.
        let _ = pipe.read_to_end(&mut answer);
        assert!(answer.is_empty());
    }
    // Un disque qui n'existe pas a la même réponse que tout autre échec.
    let mut pipe = service::connect().unwrap();
    Request::List { drive: b'Q' }.write(&mut pipe).unwrap();
    assert_eq!(Reply::read(&mut pipe).unwrap(), Reply::Unavailable);
}
