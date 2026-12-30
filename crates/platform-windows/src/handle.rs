//! Identifiant du noyau, fermé automatiquement.

use windows::Win32::Foundation::{CloseHandle, HANDLE};

#[derive(Debug)]
pub(crate) struct Handle(pub(crate) HANDLE);

// SAFETY: un identifiant du noyau est valable dans tout le processus.
unsafe impl Send for Handle {}
// SAFETY: les fonctions du noyau acceptent les appels simultanés sur un même
// identifiant ; seule la fermeture est exclusive, et elle passe par Drop.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: cette valeur est seule propriétaire de l'identifiant.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
