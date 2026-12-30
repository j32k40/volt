#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod content;
#[cfg(windows)]
mod names;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod storage;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    // Lancé à l'ouverture de session, Volt reste discret ; lancé à la main, il
    // montre sa barre.
    let show = !std::env::args().any(|a| a == "--background");
    if let Err(e) = bar::run(show) {
        volt_platform_windows::shell::show_error(&format!("Volt : {e}"));
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Volt ne fonctionne que sous Windows 10/11.");
    std::process::exit(1);
}
