//! Tests réels, exécutés sur Windows par la CI.
#![cfg(windows)]

use std::sync::mpsc;
use std::time::Duration;
use volt_core::hotkey::Hotkey;
use volt_platform_windows::hotkey::{HotkeyError, HotkeyListener};
use volt_platform_windows::{apps, com::Com, icon, instance, shell, window};

#[test]
fn taken_hotkey_is_reported_then_released() {
    let key = Hotkey::parse("Ctrl+Alt+Shift+F23").unwrap();
    let first = HotkeyListener::start(key, || {}).unwrap();
    assert!(matches!(
        HotkeyListener::start(key, || {}),
        Err(HotkeyError::Taken)
    ));
    drop(first);
    HotkeyListener::start(key, || {}).unwrap();
}

#[test]
fn start_menu_apps_are_listed_with_icons() {
    let _com = Com::init().unwrap();
    let apps = apps::list().unwrap();
    println!("{} applis", apps.len());
    assert!(!apps.is_empty());
    let icons: Vec<_> = apps.iter().filter_map(|a| apps::icon(a, 32).ok()).collect();
    println!("{} icônes", icons.len());
    assert!(icons.len() * 10 >= apps.len() * 9);
    for icon in icons {
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
        assert!(icon.rgba.iter().any(|b| *b != 0));
        // Sinon, le mélange des couleurs déborde à l'affichage.
        let valid = |p: &[u8; 4]| p[..3].iter().all(|c| *c <= p[3]);
        assert!(icon.rgba.as_chunks::<4>().0.iter().all(valid));
    }
}

#[test]
fn file_icon_and_hostile_names() {
    let _com = Com::init().unwrap();
    let exe = std::env::current_exe().unwrap();
    assert!(icon::of_path(exe.to_str().unwrap().as_bytes(), 32).is_ok());
    assert!(icon::of_path(br"C:\absent\rien.txt", 32).is_err());
    assert!(shell::open_path(b"C:\\a\0b").is_err());
    for bad in ["file:///C:/Windows", "calc.exe", "ms-settings:", "HTTPS"] {
        assert!(shell::open_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn second_instance_wakes_the_first() {
    let name = format!("volt-test-{}", std::process::id());
    let instance::Instance::First(first) = instance::acquire(&name).unwrap() else {
        panic!("déjà lancé");
    };
    let (tx, rx) = mpsc::channel();
    let quit = tx.clone();
    first
        .listen(
            move || tx.send("show").unwrap(),
            move || quit.send("quit").unwrap(),
        )
        .unwrap();
    assert!(matches!(
        instance::acquire(&name).unwrap(),
        instance::Instance::AlreadyRunning
    ));
    let limit = Duration::from_secs(5);
    assert_eq!(rx.recv_timeout(limit).unwrap(), "show");
    // Ce processus reste en vie : la demande arrive, mais l'attente expire.
    let ended = instance::ask_to_quit(&name, Duration::from_millis(200)).unwrap();
    assert!(!ended);
    assert_eq!(rx.recv_timeout(limit).unwrap(), "quit");
    assert!(instance::ask_to_quit("volt-test-absent", limit).unwrap());
}

#[test]
fn a_screen_is_found() {
    let s = window::screen_at_cursor().unwrap();
    println!("{s:?}");
    assert!(s.width > 0 && s.height > 0 && s.scale >= 1.0);
}

#[test]
fn disk_changes_arrive_live() {
    use volt_core::files::Change;
    use volt_platform_windows::drives::{self, Event, Watch};

    assert!(
        drives::local()
            .iter()
            .any(|d| d == std::path::Path::new(r"C:\"))
    );
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_owned();
    let (tx, rx) = mpsc::channel();
    let watcher = drives::watch(&root, Watch::Names, move |e| {
        if let Event::Changes(list) = e {
            list.into_iter().for_each(|c| tx.send(c).unwrap());
        }
    })
    .unwrap();
    let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
    std::fs::write(root.join("été.txt"), "").unwrap();
    assert_eq!(next(), Change::Added(root.join("été.txt")));
    std::fs::rename(root.join("été.txt"), root.join("b.txt")).unwrap();
    assert_eq!(
        next(),
        Change::Renamed(root.join("été.txt"), root.join("b.txt"))
    );
    std::fs::remove_file(root.join("b.txt")).unwrap();
    assert_eq!(next(), Change::Removed(root.join("b.txt")));
    drop(watcher);
}

#[test]
fn too_many_changes_are_reported_as_overflow() {
    use volt_platform_windows::drives::{self, Event, Watch};

    let tmp = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let _watcher = drives::watch(tmp.path(), Watch::Names, move |e| {
        if matches!(e, Event::Overflow) {
            let _ = tx.send(());
        }
        // Un lecteur lent, pour que le tampon du noyau déborde.
        std::thread::sleep(Duration::from_millis(300));
    })
    .unwrap();
    let long = "x".repeat(120);
    for i in 0..4_000 {
        std::fs::write(tmp.path().join(format!("{long}{i}")), "").unwrap();
    }
    rx.recv_timeout(Duration::from_secs(20)).unwrap();
}

#[test]
fn private_folder_is_closed_to_others() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("prive");
    std::fs::create_dir(&dir).unwrap();
    volt_platform_windows::acl::make_private(&dir).unwrap();
    std::fs::write(dir.join("a"), "").unwrap();
    for path in [dir.clone(), dir.join("a")] {
        let out = std::process::Command::new("icacls")
            .arg(&path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        println!("{text}");
        // Exactement deux droits : l'utilisateur et le système.
        assert_eq!(text.matches(":(").count(), 2, "{text}");
        assert!(text.contains("SYSTEM") && !text.contains("Everyone") && !text.contains("BUILTIN"));
    }
}
