//! Instance unique : relancer Volt affiche la barre de l'instance en cours.

use crate::handle::Handle;
use crate::{Result, wide};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForMultipleObjects,
};
use windows::core::PCWSTR;

pub enum Instance {
    First(First),
    /// Une autre instance tourne : elle vient d'être prévenue.
    AlreadyRunning,
}

pub struct First {
    show: Handle,
    quit: Handle,
}

/// Noms propres à la session Windows de l'utilisateur.
fn names(name: &str) -> Result<[Vec<u16>; 2]> {
    Ok([
        wide(&format!(r"Local\{name}"))?,
        wide(&format!(r"Local\{name}.Quit"))?,
    ])
}

pub fn acquire(name: &str) -> Result<Instance> {
    let [show, quit] = names(name)?;
    // SAFETY: les noms se terminent par un zéro ; GetLastError est lu juste après la
    // création de l'événement qui désigne l'instance.
    let (show, quit, existed) = unsafe {
        let quit = Handle(CreateEventW(None, false, false, PCWSTR(quit.as_ptr()))?);
        let show = Handle(CreateEventW(None, false, false, PCWSTR(show.as_ptr()))?);
        (show, quit, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if existed {
        // SAFETY: `show` est ouvert.
        unsafe { SetEvent(show.0)? };
        return Ok(Instance::AlreadyRunning);
    }
    Ok(Instance::First(First { show, quit }))
}

/// Demande à l'instance en cours de se fermer et attend sa fin. `false` si elle est
/// toujours là après `limit`.
pub fn ask_to_quit(name: &str, limit: Duration) -> Result<bool> {
    let [show, quit] = names(name)?;
    // SAFETY: les noms se terminent par un zéro et vivent pendant l'appel ; chaque
    // identifiant est refermé aussitôt, pour ne pas prolonger la vie de l'événement.
    let open = |name: &[u16]| unsafe {
        OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())).map(Handle)
    };
    match open(&quit) {
        // SAFETY: `event` est ouvert avec le droit de le signaler.
        Ok(event) => unsafe { SetEvent(event.0)? },
        // Volt ne tourne pas.
        Err(_) => return Ok(true),
    }
    let start = Instant::now();
    // L'événement disparaît avec le processus qui le possède.
    while open(&show).is_ok() {
        if start.elapsed() > limit {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(true)
}

impl First {
    /// Appelle `show` à chaque nouvelle tentative de lancement, et `quit` quand la
    /// fermeture est demandée. Le fil dure autant que le processus.
    pub fn listen(
        self,
        mut show: impl FnMut() + Send + 'static,
        mut quit: impl FnMut() + Send + 'static,
    ) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("volt-instance".into())
            .spawn(move || {
                // Capture `self` entier : les événements restent ouverts.
                let this = self;
                let events = [this.show.0, this.quit.0];
                loop {
                    // SAFETY: les deux événements restent ouverts : `this` vit ici.
                    let which = unsafe { WaitForMultipleObjects(&events, false, INFINITE) };
                    if which == WAIT_OBJECT_0 {
                        show();
                    } else if which.0 == WAIT_OBJECT_0.0 + 1 {
                        quit();
                    } else {
                        return;
                    }
                }
            })
            .map(|_| ())
    }
}
