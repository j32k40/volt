//! Langue, thème et commandes système.

use crate::{Error, Result, wide};
use volt_core::commands::SystemCommand;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LPARAM, LUID,
    WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetSuspendState};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, EWX_REBOOT, EWX_SHUTDOWN, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, SetThreadPriority,
    THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_LOWEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHERB_NOCONFIRMATION,
    SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, MB_ICONINFORMATION, PostMessageW, SC_MONITORPOWER, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_SETTINGCHANGE, WM_SYSCOMMAND,
};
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
        SystemCommand::Hibernate => {
            enable_shutdown_privilege()?;
            // SAFETY: appel sans pointeur ; la veille n'est pas forcée.
            if unsafe { SetSuspendState(1, 0, 0) } != 0 {
                Ok(())
            } else {
                Err(Error::from_thread())
            }
        }
        SystemCommand::ScreenOff => {
            // Le relâchement de la touche Entrée rallumerait aussitôt l'écran.
            std::thread::sleep(std::time::Duration::from_millis(700));
            const OFF: isize = 2;
            // SAFETY: appel sans pointeur.
            unsafe {
                PostMessageW(
                    Some(HWND_BROADCAST),
                    WM_SYSCOMMAND,
                    WPARAM(SC_MONITORPOWER as usize),
                    LPARAM(OFF),
                )
            }
        }
        SystemCommand::EmptyTrash => empty_trash(),
        SystemCommand::OpenTrash => crate::shell::open_known("shell:RecycleBinFolder"),
        SystemCommand::Mute => crate::input::press(VK_VOLUME_MUTE),
        SystemCommand::VolumeUp => crate::input::press(VK_VOLUME_UP),
        SystemCommand::VolumeDown => crate::input::press(VK_VOLUME_DOWN),
        SystemCommand::PlayPause => crate::input::press(VK_MEDIA_PLAY_PAUSE),
        SystemCommand::NextTrack => crate::input::press(VK_MEDIA_NEXT_TRACK),
        SystemCommand::PreviousTrack => crate::input::press(VK_MEDIA_PREV_TRACK),
        SystemCommand::DarkMode => set_dark_mode(!prefers_dark()),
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

/// La confirmation est à la charge de l'appelant.
fn empty_trash() -> Result<()> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` annonce sa taille et reste valide pendant l'appel ; sans dossier, toutes
    // les corbeilles de l'utilisateur sont visées.
    unsafe {
        SHQueryRecycleBinW(None, &mut info)?;
        // Windows répond par une erreur si elle est déjà vide.
        if info.i64NumItems == 0 {
            return Ok(());
        }
        SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION)
    }
}

/// Change le thème de Windows et des applis, puis les prévient.
fn set_dark_mode(dark: bool) -> Result<()> {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")?;
    let light = u32::from(!dark);
    for name in ["AppsUseLightTheme", "SystemUsesLightTheme"] {
        let name = wide(name)?;
        // SAFETY: chaînes terminées par un zéro ; `light` est un DWORD de la taille annoncée.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                REG_DWORD.0,
                Some((&raw const light).cast()),
                size_of::<u32>() as u32,
            )
            .ok()?;
        }
    }
    let what = wide("ImmersiveColorSet")?;
    // SAFETY: la chaîne vit pendant l'appel, qui attend chaque appli au plus 100 ms.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            100,
            None,
        );
    }
    Ok(())
}

/// Vrai si un jeu, une vidéo ou une présentation occupe tout l'écran.
pub fn is_full_screen() -> bool {
    // SAFETY: appel sans argument.
    let state = unsafe { SHQueryUserNotificationState() };
    state.is_ok_and(|s| {
        [
            QUNS_BUSY,
            QUNS_RUNNING_D3D_FULL_SCREEN,
            QUNS_PRESENTATION_MODE,
        ]
        .contains(&s)
    })
}

/// Son d'avertissement de Windows.
pub fn beep() {
    // SAFETY: appel sans pointeur.
    let _ = unsafe { MessageBeep(MB_ICONINFORMATION) };
}

/// Dossier d'installation de Steam, s'il est installé.
pub fn steam_folder() -> Option<String> {
    let (key, name) = (wide(r"Software\Valve\Steam").ok()?, wide("SteamPath").ok()?);
    let mut path = [0u16; 1024];
    let mut size = size_of_val(&path) as u32;
    // SAFETY: chaînes terminées par un zéro ; `size` donne la taille du tampon, et Windows
    // termine lui-même le texte par un zéro.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(path.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    let len = path.iter().position(|u| *u == 0)?;
    Some(String::from_utf16_lossy(&path[..len]))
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

/// Vrai si l'ordinateur fonctionne sur batterie.
pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` est valide pendant l'appel.
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}

/// À appeler en premier : ce processus ne cherche plus ses bibliothèques que dans le
/// dossier de Windows, jamais à côté du programme ou d'un document.
pub fn load_only_system_libraries() {
    // SAFETY: appel sans pointeur. Un échec laisse l'ordre de recherche habituel, déjà
    // limité pour les bibliothèques liées à la compilation.
    let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

/// Laisse le processeur aux autres fils, sans ralentir les accès au disque.
pub fn yield_processor() {
    // SAFETY: agit seulement sur le fil courant. Un échec laisse la priorité normale.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Passe le fil courant en arrière-plan : processeur, disque et mémoire cèdent la
/// place à tout le reste.
pub fn enter_background() {
    // SAFETY: agit seulement sur le fil courant. Un échec laisse la priorité normale.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

/// Vrai si Volt est lancé à l'ouverture de session.
pub fn starts_with_windows() -> bool {
    let (Ok(key), Ok(name)) = (wide(RUN_KEY), wide("Volt")) else {
        return false;
    };
    if is_switched_off() {
        return false;
    }
    // SAFETY: chaînes terminées par un zéro ; seule l'existence est demandée.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    }
    .is_ok()
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Choix fait dans le Gestionnaire des tâches ou les Paramètres, qui l'emporte.
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Vrai si l'utilisateur a désactivé ce lancement depuis Windows. Le premier octet est alors
/// impair ; Windows ne documente pas ce format.
fn is_switched_off() -> bool {
    let (Ok(key), Ok(name)) = (wide(APPROVED_KEY), wide("Volt")) else {
        return false;
    };
    let mut state = [0u8; 12];
    let mut len = size_of_val(&state) as u32;
    // SAFETY: chaînes terminées par un zéro ; le tampon et sa taille vont ensemble.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(state.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    read.is_ok() && len > 0 && state[0] & 1 == 1
}

/// Retire cette valeur, si elle existe.
fn delete_value(key: PCWSTR, name: PCWSTR) -> Result<()> {
    // SAFETY: chaînes terminées par un zéro, vivantes pendant l'appel.
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) };
    if status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        status.ok()
    }
}

/// Active ou retire le lancement à l'ouverture de session, pour cet utilisateur.
pub fn set_start_with_windows(enabled: bool) -> Result<()> {
    let (key, name) = (wide(RUN_KEY)?, wide("Volt")?);
    let (key, name) = (PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()));
    // Demandé dans Volt : le choix fait auparavant dans Windows ne tient plus.
    let approved = wide(APPROVED_KEY)?;
    delete_value(PCWSTR(approved.as_ptr()), name)?;
    if !enabled {
        return delete_value(key, name);
    }
    let exe = std::env::current_exe().map_err(Error::from)?;
    // Le chemin de Volt lui-même, entre guillemets : `"` est interdit dans un nom.
    let command = wide(&format!("\"{}\" --background", exe.display()))?;
    // SAFETY: la taille transmise est celle de `command`, zéro final compris.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            size_of_val(&command[..]) as u32,
        )
    }
    .ok()
}
