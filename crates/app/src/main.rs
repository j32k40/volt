#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[cfg(windows)]
mod bar;
#[cfg(windows)]
mod storage;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    if let Err(e) = bar::run() {
        volt_platform_windows::shell::show_error(&format!("Volt : {e}"));
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Volt ne fonctionne que sous Windows 10/11.");
    std::process::exit(1);
}
