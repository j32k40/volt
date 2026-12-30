//! Choix d'un dossier avec la fenêtre standard de Windows.

use crate::Result;
use crate::shell::take_string;
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};

/// `None` si l'utilisateur annule. COM doit être actif sur ce fil.
pub fn pick_folder() -> Result<Option<String>> {
    // SAFETY: interfaces COM gérées par la crate `windows` ; la chaîne renvoyée
    // est reprise et libérée par `take_string`.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        match dialog.Show(None) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            other => other?,
        }
        dialog
            .GetResult()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map(|s| Some(take_string(s)))
    }
}
