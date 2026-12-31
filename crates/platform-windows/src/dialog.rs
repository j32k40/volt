//! Choix d'un dossier avec la fenêtre standard de Windows.

use crate::Result;
use crate::com::Com;
use crate::shell::take_string;
use crate::window::Window;
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};

/// `None` si l'utilisateur annule. Bloque ce fil : à ne pas appeler depuis celui de
/// l'interface. `owner` reste inactive tant que le choix est ouvert.
pub fn pick_folder(owner: Window) -> Result<Option<String>> {
    let _com = Com::init()?;
    // SAFETY: interfaces COM gérées par la crate `windows` ; la chaîne renvoyée
    // est reprise et libérée par `take_string`.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        match dialog.Show(Some(owner.hwnd())) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            other => other?,
        }
        dialog
            .GetResult()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map(|s| Some(take_string(s)))
    }
}
