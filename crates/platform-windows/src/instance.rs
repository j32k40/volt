//! Instance unique : relancer Volt affiche la barre de l'instance en cours.

use crate::{Result, wide};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::core::PCWSTR;

struct Event(HANDLE);

// SAFETY: un identifiant d'événement du noyau est utilisable depuis tout fil.
unsafe impl Send for Event {}
// SAFETY: SetEvent et WaitForSingleObject acceptent les appels simultanés.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: identifiant créé par CreateEventW et fermé une seule fois.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub enum Instance {
    First(First),
    /// Une autre instance tourne : elle vient d'être prévenue.
    AlreadyRunning,
}

pub struct First(Event);

/// `name` est propre à la session Windows de l'utilisateur.
pub fn acquire(name: &str) -> Result<Instance> {
    let name = wide(&format!("Local\\{name}"))?;
    // SAFETY: `name` se termine par un zéro ; GetLastError est lu juste après.
    let (event, existed) = unsafe {
        let handle = CreateEventW(None, false, false, PCWSTR(name.as_ptr()))?;
        (Event(handle), GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if existed {
        // SAFETY: `event` est ouvert.
        unsafe { SetEvent(event.0)? };
        return Ok(Instance::AlreadyRunning);
    }
    Ok(Instance::First(First(event)))
}

impl First {
    /// Appelle `show` à chaque nouvelle tentative de lancement. Le fil dure
    /// autant que le processus.
    pub fn on_relaunch(self, mut show: impl FnMut() + Send + 'static) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("volt-instance".into())
            .spawn(move || {
                let First(event) = self;
                // SAFETY: `event` reste ouvert pendant toute la boucle.
                while unsafe { WaitForSingleObject(event.0, INFINITE) } == WAIT_OBJECT_0 {
                    show();
                }
            })
            .map(|_| ())
    }
}
