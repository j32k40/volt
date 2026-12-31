//! Service privilégié et minimal. Il ne contient aucune commande d'écriture ni
//! d'exécution, et ne révèle à un client que les noms qu'il pourrait lister.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[cfg(windows)]
mod answer;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use volt_platform_windows::{service, system};
    system::load_only_system_libraries();
    let done = match std::env::args().nth(1).as_deref() {
        Some("install") => service::install(),
        Some("uninstall") => service::uninstall(),
        // Lancé par Windows.
        None => service::run(answer::serve),
        Some(_) => return std::process::ExitCode::from(2),
    };
    match done {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("volt-service : {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("volt-service ne fonctionne que sous Windows.");
    std::process::exit(1);
}
