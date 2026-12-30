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
    let icon = apps::icon(&apps[0], 32).unwrap();
    assert_eq!(icon.rgba.len(), 32 * 32 * 4);
    assert!(icon.rgba.iter().any(|b| *b != 0));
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
    first.on_relaunch(move || tx.send(()).unwrap()).unwrap();
    assert!(matches!(
        instance::acquire(&name).unwrap(),
        instance::Instance::AlreadyRunning
    ));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
}

#[test]
fn a_screen_is_found() {
    let s = window::screen_at_cursor().unwrap();
    println!("{s:?}");
    assert!(s.width > 0 && s.height > 0 && s.scale >= 1.0);
}
