//! Tests réels, exécutés sur Windows par la CI.
#![cfg(windows)]

use std::sync::mpsc;
use std::time::Duration;
use volt_core::hotkey::Hotkey;
use volt_platform_windows::hotkey::{HotkeyError, HotkeyListener};
use volt_platform_windows::{apps, com::Com, icon, instance, shell, system, window};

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
    assert!(icon::of_program(exe.to_str().unwrap().as_bytes(), 32).is_ok());
    assert!(icon::of_program(br"C:\absent\rien.exe", 32).is_err());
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
    let (written, all_written) = mpsc::channel::<()>();
    let _watcher = drives::watch(tmp.path(), Watch::Names, move |e| {
        if matches!(e, Event::Overflow) {
            let _ = tx.send(());
        }
        // Ne lit plus rien avant la fin des écritures : le tampon du noyau, quatre fois
        // trop petit, déborde alors quelle que soit la vitesse de la machine.
        let _ = all_written.recv();
    })
    .unwrap();
    let long = "x".repeat(120);
    for i in 0..4_000 {
        std::fs::write(tmp.path().join(format!("{long}{i}")), "").unwrap();
    }
    drop(written);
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

#[test]
fn a_fake_server_does_not_get_the_identity_of_the_client() {
    use std::io::{Read, Write};
    use volt_platform_windows::pipe::Pipe;

    let name = format!("volt-essai-{}", std::process::id());
    let (tell_connected, connected) = mpsc::channel();
    let (tell_result, result) = mpsc::channel();
    let mut server = Pipe::listen(&name, true).unwrap();
    let mut second = Pipe::listen(&name, false).unwrap();
    let thread = std::thread::spawn(move || {
        server.accept().unwrap();
        connected.recv().unwrap();
        // Le client est connecté et n'a encore rien écrit.
        tell_result.send(server.impersonate().is_ok()).unwrap();
        // Témoin : après une écriture, un vrai service prend bien son identité.
        second.accept().unwrap();
        second.read_exact(&mut [0]).unwrap();
        second.impersonate().is_ok()
    });
    let refused = Pipe::connect(&name, |_| {
        tell_connected.send(()).unwrap();
        assert!(
            !result.recv().unwrap(),
            "identité transmise dès l'ouverture"
        );
        false
    });
    assert!(refused.is_err());
    let mut client = Pipe::connect(&name, |pid| pid == std::process::id()).unwrap();
    client.write_all(&[1]).unwrap();
    assert!(thread.join().unwrap());
}

#[test]
fn icons_come_from_types_and_programs() {
    use volt_platform_windows::{com::Com, icon};

    let _com = Com::init().unwrap();
    let drawn = |i: icon::Icon| {
        assert_eq!(i.rgba.len(), (i.size * i.size * 4) as usize);
        i.rgba.iter().any(|b| *b != 0)
    };
    for extension in ["txt", "lnk", "url", "", "extension-inconnue"] {
        assert!(drawn(icon::of_type(extension).unwrap()), "{extension}");
    }
    assert!(drawn(icon::of_folder().unwrap()));
    assert_ne!(
        icon::of_folder().unwrap().rgba,
        icon::of_type("txt").unwrap().rgba
    );
    assert!(drawn(
        icon::of_program(br"C:\Windows\explorer.exe", 56).unwrap()
    ));
    assert!(icon::of_program(br"C:\Windows", 56).is_err());
    assert!(icon::of_program(br"C:\absent.exe", 56).is_err());
}

/// Lancé explicitement en CI : demande des droits d'administrateur.
#[test]
#[ignore = "crée et monte un disque virtuel"]
fn a_drive_that_comes_and_goes_is_followed() {
    use volt_platform_windows::drives::{self, Event, Watch};
    use volt_platform_windows::volumes;

    // Un chemin sans nom court (8.3), pour que Windows reconnaisse l'image montée.
    let tmp = tempfile::tempdir_in(std::env::var_os("PUBLIC").unwrap()).unwrap();
    let disk = tmp.path().join("essai.vhd");
    let script = tmp.path().join("ordres.txt");
    let diskpart = |orders: &str| {
        let text = orders.replace("DISQUE", &format!("vdisk file=\"{}\"", disk.display()));
        std::fs::write(&script, text).unwrap();
        let out = std::process::Command::new("diskpart")
            .arg("/s")
            .arg(&script)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{text}");
    };
    diskpart("create DISQUE maximum=64 type=expandable");

    let (tx, changed) = mpsc::channel();
    volumes::on_change(move || {
        let _ = tx.send(());
    })
    .unwrap();
    let limit = Duration::from_secs(30);
    let root = std::path::Path::new(r"V:\");
    diskpart(
        "select DISQUE\nattach vdisk\ncreate partition primary\nformat fs=ntfs quick\nassign letter=V",
    );
    changed.recv_timeout(limit).expect("arrivée non signalée");
    assert!(drives::local().iter().any(|d| d == root));

    let (tx, events) = mpsc::channel();
    let watcher = drives::watch(root, Watch::Names, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    std::fs::write(root.join("a.txt"), "").unwrap();
    assert!(matches!(
        events.recv_timeout(limit).unwrap(),
        Event::Changes(_)
    ));
    while changed.try_recv().is_ok() {}
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Dismount-DiskImage -ImagePath $env:VHD",
        ])
        .env("VHD", &disk)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    while let Event::Changes(_) | Event::Overflow =
        events.recv_timeout(limit).expect("départ non signalé")
    {}
    changed.recv_timeout(limit).expect("départ non annoncé");
    assert!(!drives::local().iter().any(|d| d == root));
    drop(watcher);
}

#[test]
fn startup_switched_off_in_windows_is_seen() {
    // Change le démarrage de la session : seulement sur une machine d'essai.
    if std::env::var_os("CI").is_none() {
        return;
    }
    system::set_start_with_windows(true).unwrap();
    assert!(system::starts_with_windows());
    // Comme le Gestionnaire des tâches.
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    let mut reg = std::process::Command::new("reg");
    reg.args(["add", key, "/v", "Volt", "/t", "REG_BINARY", "/d"]);
    let done = reg
        .args(["030000000000000000000000", "/f"])
        .status()
        .unwrap();
    assert!(done.success() && !system::starts_with_windows());
    system::set_start_with_windows(true).unwrap();
    assert!(system::starts_with_windows());
    system::set_start_with_windows(false).unwrap();
    assert!(!system::starts_with_windows());
}

#[test]
fn protected_data_is_unreadable_and_tamper_evident() {
    use volt_platform_windows::protect::{protect, unprotect};
    let text = b"un texte retenu par l'historique";
    let mut hidden = protect(text).unwrap();
    assert!(!hidden.windows(8).any(|w| text.windows(8).any(|t| t == w)));
    assert_eq!(unprotect(&hidden).unwrap(), text);
    assert_eq!(unprotect(&protect(b"").unwrap()).unwrap(), b"");
    let middle = hidden.len() / 2;
    hidden[middle] ^= 1;
    assert!(unprotect(&hidden).is_err());
    assert!(unprotect(b"").is_err());
}

#[test]
fn copies_marked_as_private_are_never_seen() {
    use volt_platform_windows::clipboard::{Watcher, copy, copy_marked};
    let (tx, rx) = std::sync::mpsc::channel();
    let watcher = Watcher::start(1_000, move |text| drop(tx.send(text))).unwrap();
    for mark in [
        "ExcludeClipboardContentFromMonitorProcessing",
        "Clipboard Viewer Ignore",
        "CanIncludeInClipboardHistory",
    ] {
        copy_marked("tournesol", mark).unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    copy("x".repeat(2_000).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    copy("Été\r\nà la mer".as_bytes()).unwrap();
    let first = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first, "Été\r\nà la mer");
    drop(watcher);
    // Une fois le suivi arrêté, plus rien n'est lu.
    copy(b"plus tard").unwrap();
    assert!(rx.recv_timeout(Duration::from_secs(1)).is_err());
}

#[test]
fn programs_are_listed_and_stopped() {
    use volt_platform_windows::tasks;
    let mut child = std::process::Command::new("ping.exe")
        .args(["-n", "60", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let all = tasks::programs().unwrap();
    let pids = all
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("ping.exe"))
        .map(|(_, pids)| pids.clone())
        .unwrap();
    assert!(pids.contains(&child.id()));
    // Un autre nom : ce numéro a pu être repris par un autre programme.
    tasks::stop("autre.exe", &[child.id()]).unwrap();
    assert!(child.try_wait().unwrap().is_none());
    tasks::stop("ping.exe", &[child.id()]).unwrap();
    assert!(!child.wait().unwrap().success());
    tasks::windows();
}

#[test]
fn this_computer_has_an_address() {
    let all = volt_platform_windows::network::addresses().unwrap();
    assert!(all.iter().any(|(_, ip)| ip.is_ipv4()), "{all:?}");
}

#[test]
fn only_known_settings_and_hosts_are_opened() {
    use volt_platform_windows::shell::{open_settings_page, open_ssh};
    for target in [
        "ms-settings:a b",
        "control:X /y",
        "https://example.com",
        "x",
    ] {
        assert!(open_settings_page(target).is_err(), "{target}");
    }
    for host in ["", "-oProxyCommand=calc", "a b", "a;b"] {
        assert!(open_ssh(host).is_err(), "{host}");
    }
}
