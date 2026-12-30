//! Langue, thème et commandes système.

use crate::{Error, Result, wide};
use volt_core::commands::SystemCommand;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::PCWSTR;

/// Nom des paramètres régionaux de l'utilisateur, comme « fr-FR ».
pub fn locale() -> String {
    let mut name = [0u16; 85];
    // SAFETY: le tampon a la taille maximale documentée et sa longueur est connue
    // de l'appel, qui renvoie le nombre d'unités écrites, zéro final compris.
    let len = unsafe { GetUserDefaultLocaleName(&mut name) };
    let len = usize::try_from(len).unwrap_or(0).saturating_sub(1);
    String::from_utf16_lossy(&name[..len])
}

/// Vrai si les applis doivent être sombres selon les réglages de Windows.
pub fn prefers_dark() -> bool {
    let (Ok(key), Ok(value)) = (
        wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        wide("AppsUseLightTheme"),
    ) else {
        return false;
    };
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: chaînes terminées par un zéro ; `light` et `size` décrivent une
    // zone de 4 octets, et seul un DWORD est accepté.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && light == 0
}

/// Exécute une commande système. La confirmation est à la charge de l'appelant.
pub fn run(command: SystemCommand) -> Result<()> {
    match command {
        // SAFETY: appel sans argument.
        SystemCommand::Lock => unsafe { LockWorkStation() },
        SystemCommand::Sleep => {
            enable_shutdown_privilege()?;
            // SAFETY: appel sans pointeur ; la veille n'est pas forcée.
            if unsafe { SetSuspendState(0, 0, 0) } != 0 {
                Ok(())
            } else {
                Err(Error::from_thread())
            }
        }
        SystemCommand::SignOut => exit(EWX_LOGOFF),
        SystemCommand::Restart => {
            enable_shutdown_privilege()?;
            exit(EWX_REBOOT)
        }
        SystemCommand::ShutDown => {
            enable_shutdown_privilege()?;
            exit(EWX_SHUTDOWN)
        }
    }
}

/// Sans EWX_FORCE : une appli avec du travail non enregistré peut s'y opposer.
fn exit(how: EXIT_WINDOWS_FLAGS) -> Result<()> {
    // SAFETY: appel sans pointeur.
    unsafe { ExitWindowsEx(how, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED) }
}

struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: jeton ouvert par OpenProcessToken et fermé une seule fois.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Tout utilisateur possède ce privilège, désactivé tant qu'il n'est pas demandé.
fn enable_shutdown_privilege() -> Result<()> {
    let mut handle = HANDLE::default();
    let mut luid = LUID::default();
    // SAFETY: `handle` et `luid` sont valides pendant les appels, et `privileges`
    // annonce exactement l'unique élément qu'il contient.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut handle,
        )?;
        let token = Token(handle);
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid)?;
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        AdjustTokenPrivileges(token.0, false, Some(&privileges), 0, None, None)?;
        // L'appel réussit même si le privilège n'a pas été accordé.
        if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
            return Err(ERROR_NOT_ALL_ASSIGNED.to_hresult().into());
        }
    }
    Ok(())
}
