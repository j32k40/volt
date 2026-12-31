//! Ouverture et affichage dans l'Explorateur.
//!
//! Tout passe par des identifiants d'objet (PIDL) : aucun nom de fichier n'entre
//! dans une ligne de commande.

use crate::{Result, wide, wide_units};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
    SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{PCWSTR, PWSTR, w};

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

/// Ouvre l'objet en demandant l'accord de l'administrateur : c'est Windows qui le demande.
pub(crate) fn execute_as_admin(item: &ItemId) -> Result<()> {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpIDList: item.as_ptr().cast_mut().cast(),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: comme pour `execute`.
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn open_path_as_admin(path: &[u8]) -> Result<()> {
    execute_as_admin(&ItemId::from_path(path)?)
}

/// Ouvre un objet du shell désigné par un nom fixe, comme « shell:RecycleBinFolder ».
pub(crate) fn open_known(name: &str) -> Result<()> {
    execute(&ItemId::parse(name)?)
}

/// Lance un programme de Windows, désigné depuis son dossier système.
fn start_system(program: &str, parameters: &str) -> Result<()> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    start(&format!(r"{root}\System32\{program}"), parameters)
}

fn start(file: &str, parameters: &str) -> Result<()> {
    let (file, parameters) = (wide(file)?, wide(parameters)?);
    let home = wide(&std::env::var("USERPROFILE").unwrap_or_default())?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: PCWSTR(home.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` est complet ; ses chaînes se terminent par un zéro et vivent plus
    // longtemps que l'appel synchrone.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Ouvre une page des Paramètres (« ms-settings:… ») ou du Panneau de configuration
/// (« control:… »).
pub fn open_settings_page(target: &str) -> Result<()> {
    let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    match target.split_once(':') {
        Some(("ms-settings", page)) if plain(page) => start(target, ""),
        Some(("control", page)) if plain(page) => {
            start_system("control.exe", &format!("/name Microsoft.{page}"))
        }
        _ => Err(E_INVALIDARG.into()),
    }
}

/// Exécute la commande tapée par l'utilisateur dans une invite de commandes, qui reste
/// ouverte. Ce texte ne doit jamais venir d'ailleurs que du clavier.
pub fn run_typed_command(command: &str) -> Result<()> {
    // Avec /s, cmd retire seulement ces guillemets-ci et laisse ceux de l'utilisateur.
    start_system("cmd.exe", &format!("/s /k \"{command}\""))
}

/// `host` vient du fichier de réglages de SSH.
pub fn open_ssh(host: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@');
    if host.is_empty() || host.starts_with('-') || !host.chars().all(plain) {
        return Err(E_INVALIDARG.into());
    }
    start_system(r"OpenSSH\ssh.exe", host)
}

/// Lance un jeu installé par Steam.
pub fn open_steam_game(id: u32) -> Result<()> {
    start(&format!("steam://rungameid/{id}"), "")
}

/// Ouvre l'Explorateur avec le fichier sélectionné.
pub fn reveal(path: &[u8]) -> Result<()> {
    let item = ItemId::from_path(path)?;
    // SAFETY: `item` est un identifiant absolu valide pendant l'appel ; sans
    // liste d'enfants, l'objet lui-même est sélectionné dans son dossier.
    unsafe { SHOpenFolderAndSelectItems(item.as_ptr(), None, 0) }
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
