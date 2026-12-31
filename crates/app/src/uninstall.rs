//! Fermeture demandée de l'extérieur, et retrait de ce que Volt a mis dans Windows.

use crate::bar::{INSTANCE, texts_for};
use crate::storage::Storage;
use std::error::Error;
use std::time::Duration;
use volt_platform_windows::{com::Com, instance, sandbox, service, system};

const LIMIT: Duration = Duration::from_secs(10);

pub fn quit() -> Result<(), Box<dyn Error>> {
    if instance::ask_to_quit(INSTANCE, LIMIT)? {
        Ok(())
    } else {
        Err(texts_for(&Storage::open()?.config().0).still_running.into())
    }
}

/// Retire le lancement automatique, l'identité du bac à sable et le service NTFS.
/// Les fichiers de Volt et son index sont à supprimer ensuite.
pub fn run() -> Result<(), Box<dyn Error>> {
    quit()?;
    let storage = Storage::open()?;
    // D'abord ce que l'utilisateur peut refuser : rien d'autre n'a alors changé.
    if service::is_installed() {
        let _com = Com::init()?;
        service::change(&storage.service(), false)
            .map_err(|e| format!("{} {e}", texts_for(&storage.config().0).service_kept))?;
    }
    let removed = [
        system::set_start_with_windows(false),
        sandbox::remove_profile(),
    ];
    for result in removed {
        result?;
    }
    Ok(())
}
