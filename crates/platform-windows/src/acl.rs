//! Droits d'accès aux fichiers de Volt.

use crate::handle::Handle;
use crate::{Result, wide};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::{ERROR_NOT_SUPPORTED, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetNamedSecurityInfoW,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
use windows::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, PCWSTR, PWSTR};

/// Mémoire allouée par Windows avec LocalAlloc.
struct Local(HLOCAL);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: bloc alloué par Windows pour l'appelant, libéré une seule fois.
        unsafe { LocalFree(Some(self.0)) };
    }
}

/// SID sous forme de texte (« S-1-5-21-… »).
pub(crate) fn sid_text(sid: PSID) -> Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: l'appelant fournit un SID valide ; la chaîne reçue se termine par un
    // zéro et est libérée par `Local`.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let _free = Local(HLOCAL(text.as_ptr().cast()));
        Ok(String::from_utf16_lossy(text.as_wide()))
    }
}

pub(crate) fn current_user_sid() -> Result<String> {
    let mut token = HANDLE::default();
    // Des `u64`, pour l'alignement de TOKEN_USER. Un SID fait 68 octets au plus.
    let mut info = [0u64; 32];
    let mut len = 0;
    // SAFETY: `info` est assez grand et aligné ; le SID lu pointe dans `info`, qui
    // vit jusqu'à la fin de la conversion.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(info.as_mut_ptr().cast()),
            size_of_val(&info) as u32,
            &mut len,
        )?;
        sid_text((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

/// Remplace les droits de `path` par ceux de `sddl`, sans héritage du parent.
fn set(path: &Path, sddl: &str) -> Result<()> {
    let sddl = wide(sddl)?;
    let path = crate::wide_units(path.as_os_str().encode_wide().collect())?;
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let (mut present, mut defaulted) = (BOOL(0), BOOL(0));
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: chaînes terminées par un zéro. La DACL pointe dans le descripteur,
    // libéré après son utilisation.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let _free = Local(HLOCAL(descriptor.0));
        GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted)?;
        SetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl),
            None,
        )
        .ok()
    }
}

/// Vrai si le disque de ce dossier enregistre des droits d'accès. Ce n'est pas le cas
/// de FAT et d'exFAT, où les changer peut réussir sans rien protéger.
fn has_access_rights(dir: &Path) -> Result<bool> {
    let dir = crate::wide_units(dir.as_os_str().encode_wide().collect())?;
    // MAX_PATH, plus le zéro final.
    let mut root = [0u16; 261];
    let mut flags = 0;
    // SAFETY: `dir` se termine par un zéro ; `root` est transmis avec sa taille, et
    // Windows le termine par un zéro.
    unsafe {
        GetVolumePathNameW(PCWSTR(dir.as_ptr()), &mut root)?;
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            None,
            None,
            None,
            Some(&mut flags),
            None,
        )?;
    }
    Ok(flags & FILE_PERSISTENT_ACLS != 0)
}

/// Réserve un dossier, et ce qu'il contiendra, à l'utilisateur et au système. Échoue
/// si le disque ne le permet pas.
pub fn make_private(dir: &Path) -> Result<()> {
    if !has_access_rights(dir)? {
        return Err(ERROR_NOT_SUPPORTED.into());
    }
    let user = current_user_sid()?;
    set(dir, &format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{user})"))
}

/// Copie exécutable par le bac à sable `container`, modifiable par personne
/// d'autre que l'utilisateur et le système.
pub(crate) fn allow_execute(file: &Path, container: &str) -> Result<()> {
    let user = current_user_sid()?;
    set(
        file,
        &format!("D:P(A;;FA;;;SY)(A;;FA;;;{user})(A;;FRFX;;;{container})"),
    )
}
