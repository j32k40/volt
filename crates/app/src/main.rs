#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod content;
#[cfg(windows)]
mod live;
#[cfg(windows)]
mod names;
#[cfg(windows)]
mod sense;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod storage;
#[cfg(windows)]
mod uninstall;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    volt_platform_windows::system::load_only_system_libraries();
    let done = match std::env::args().nth(1).as_deref() {
        // Avant une mise à jour.
        Some("--quit") => uninstall::quit(),
        // Avant de supprimer les fichiers de Volt.
        Some("--uninstall") => uninstall::run(),
        // À l'ouverture de session, Volt reste discret.
        Some("--background") => bar::run(false),
        // Lancé à la main, il montre sa barre.
        _ => bar::run(true),
    };
    if let Err(e) = done {
        volt_platform_windows::shell::show_error(&format!("Volt : {e}"));
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Volt ne fonctionne que sous Windows 10/11.");
    std::process::exit(1);
}
