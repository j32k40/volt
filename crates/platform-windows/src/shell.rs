//! Ouverture, affichage dans l'Explorateur et presse-papiers.
//!
//! Tout passe par des identifiants d'objet (PIDL) : aucun nom de fichier n'entre
//! dans une ligne de commande.

use crate::{Result, wide, wide_units};
use windows::Win32::Foundation::{E_INVALIDARG, GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{PCWSTR, PWSTR};

/// Identifiant d'objet du shell, libéré automatiquement.
pub(crate) struct ItemId(*mut ITEMIDLIST);

impl ItemId {
    pub(crate) fn parse(name: &str) -> Result<Self> {
        Self::from_wide(&wide(name)?)
    }

    /// `path` est un chemin en WTF-8, tel que stocké dans l'index.
    pub(crate) fn from_path(path: &[u8]) -> Result<Self> {
        let units = volt_core::wtf8::to_wide(path).ok_or(E_INVALIDARG)?;
        Self::from_wide(&wide_units(units)?)
    }

    fn from_wide(name: &[u16]) -> Result<Self> {
        let mut id = std::ptr::null_mut();
        // SAFETY: `name` se termine par un zéro (garanti par `wide_units`) et `id`
        // reçoit un pointeur dont cette valeur devient propriétaire.
        unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut id, 0, None)? };
        Ok(Self(id))
    }

    pub(crate) fn as_ptr(&self) -> *const ITEMIDLIST {
        self.0
    }
}

impl Drop for ItemId {
    fn drop(&mut self) {
        // SAFETY: alloué par SHParseDisplayName et jamais libéré ailleurs.
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}

/// Copie puis libère une chaîne allouée par le shell.
pub(crate) fn take_string(s: PWSTR) -> String {
    // SAFETY: appelé uniquement avec une chaîne terminée par un zéro que le shell
    // vient d'allouer et dont l'appelant est propriétaire.
    unsafe {
        let text = String::from_utf16_lossy(s.as_wide());
        CoTaskMemFree(Some(s.as_ptr().cast()));
        text
    }
}

/// Ouvre l'objet avec son action par défaut. SmartScreen et l'UAC s'appliquent
/// comme depuis l'Explorateur.
pub(crate) fn execute(item: &ItemId) -> Result<()> {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpIDList: item.as_ptr().cast_mut().cast(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` est complet, sa taille est renseignée, et `item` vit plus
    // longtemps que l'appel, synchrone grâce à SEE_MASK_NOASYNC.
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn open_path(path: &[u8]) -> Result<()> {
    execute(&ItemId::from_path(path)?)
}

/// Ouvre une adresse dans le navigateur par défaut. Seuls `http` et `https` sont
/// acceptés, pour ne jamais déclencher un autre gestionnaire de protocole.
pub fn open_url(url: &str) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(E_INVALIDARG.into());
    }
    let url = wide(url)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(url.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` est complet et `url`, terminée par un zéro, vit plus
    // longtemps que l'appel synchrone.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Ouvre l'Explorateur avec le fichier sélectionné.
pub fn reveal(path: &[u8]) -> Result<()> {
    let item = ItemId::from_path(path)?;
    // SAFETY: `item` est un identifiant absolu valide pendant l'appel ; sans
    // liste d'enfants, l'objet lui-même est sélectionné dans son dossier.
    unsafe { SHOpenFolderAndSelectItems(item.as_ptr(), None, 0) }
}

/// Place un texte (UTF-16 sans perte) dans le presse-papiers.
pub fn copy_text(text: &[u8]) -> Result<()> {
    let units = volt_core::wtf8::to_wide(text).ok_or(E_INVALIDARG)?;
    let units = wide_units(units)?;
    open_clipboard()?;
    // SAFETY: le presse-papiers est ouvert par ce fil, et refermé dans tous les cas. Le
    // bloc alloué a exactement la taille copiée ; il est déverrouillé avant
    // SetClipboardData, qui en devient propriétaire seulement en cas de succès.
    unsafe {
        let fill = || {
            let block: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..]))?;
            let target = GlobalLock(block);
            let done = if target.is_null() {
                Err(crate::Error::from_thread())
            } else {
                std::ptr::copy_nonoverlapping(units.as_ptr(), target.cast(), units.len());
                let _ = GlobalUnlock(block);
                EmptyClipboard().and_then(|()| {
                    SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(block.0)))
                })
            };
            if done.is_err() {
                let _ = GlobalFree(Some(block));
            }
            done.map(|_| ())
        };
        let done = fill();
        let _ = CloseClipboard();
        done
    }
}

/// Une autre appli peut tenir le presse-papiers un court instant.
fn open_clipboard() -> Result<()> {
    let mut tries = 0;
    loop {
        // SAFETY: appel sans pointeur.
        match unsafe { OpenClipboard(None) } {
            Err(_) if tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

/// Message d'erreur modal, quand la barre elle-même ne peut pas s'afficher.
pub fn show_error(text: &str) {
    let (Ok(text), Ok(title)) = (wide(&text.replace('\0', " ")), wide("Volt")) else {
        return;
    };
    // SAFETY: les deux chaînes se terminent par un zéro et vivent pendant l'appel.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_ICONERROR,
        );
    }
}
