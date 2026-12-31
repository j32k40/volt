//! Installation, retrait et exécution du service Windows.

use crate::handle::Handle;
use crate::pipe::Pipe;
use crate::{Error, Result, wide, wide_units};
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    E_FAIL, ERROR_CALL_NOT_IMPLEMENTED, ERROR_CANCELLED, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_EXISTS, ERROR_SERVICE_NOT_ACTIVE, NO_ERROR,
};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
    RegisterServiceCtrlHandlerExW, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
    SC_STATUS_PROCESS_INFO, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS, SERVICE_AUTO_START,
    SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, SERVICE_CONFIG_SERVICE_SID_INFO,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_STOP, SERVICE_DISABLED, SERVICE_ERROR_NORMAL,
    SERVICE_QUERY_STATUS, SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING, SERVICE_SID_INFO,
    SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus, StartServiceCtrlDispatcherW,
    StartServiceW,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
};
use windows::core::{PCWSTR, PWSTR};

pub const NAME: &str = "VoltNames";
/// SERVICE_SID_TYPE_RESTRICTED (winsvc.h), absent de la bibliothèque `windows`.
const SERVICE_SID_TYPE_RESTRICTED: u32 = 3;
const DISPLAY: &str = "Volt – indexation rapide NTFS";
/// Seuls privilèges conservés : prendre l'identité du client, et traverser les
/// dossiers. Lire un volume dépend du compte, pas d'un privilège.
const PRIVILEGES: [&str; 2] = ["SeImpersonatePrivilege", "SeChangeNotifyPrivilege"];

struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        // SAFETY: identifiant obtenu du gestionnaire de services, fermé une fois.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(access: u32) -> Result<Sc> {
    // SAFETY: gestionnaire local, sans pointeur.
    unsafe { OpenSCManagerW(None, None, access) }.map(Sc)
}

fn open(access: u32) -> Result<Sc> {
    let name = wide(NAME)?;
    let manager = manager(SC_MANAGER_CONNECT)?;
    // SAFETY: `name` se termine par un zéro et vit pendant l'appel.
    unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), access) }.map(Sc)
}

fn status(service: &Sc) -> Result<SERVICE_STATUS_PROCESS> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: la tranche couvre exactement `status`, structure sans pointeur dont
    // toute suite d'octets est une valeur valide.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        );
        QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed)?;
    }
    Ok(status)
}

/// Processus du service s'il tourne. Lisible par tout utilisateur.
pub fn running_pid() -> Option<u32> {
    let status = status(&open(SERVICE_QUERY_STATUS).ok()?).ok()?;
    (status.dwCurrentState == SERVICE_RUNNING).then_some(status.dwProcessId)
}

/// Vrai si le service est installé, qu'il tourne ou non.
pub fn is_installed() -> bool {
    open(SERVICE_QUERY_STATUS).is_ok()
}

/// Vrai si le service installé n'est pas `program`, celui livré avec cette version. Lit les
/// deux fichiers en entier : à ne pas appeler sur le fil d'interface au lancement.
pub fn is_outdated(program: &Path) -> bool {
    let installed = target().and_then(|t| std::fs::read(t).map_err(Error::from));
    match (installed, std::fs::read(program)) {
        (Ok(installed), Ok(shipped)) => is_installed() && installed != shipped,
        _ => false,
    }
}

/// Se connecte au service, après avoir vérifié que c'est bien lui.
pub fn connect() -> Result<Pipe> {
    // Sans service en marche, un tube de ce nom ne peut être qu'un imposteur.
    let service = running_pid().ok_or(ERROR_SERVICE_NOT_ACTIVE)?;
    Pipe::connect(NAME, |pid| pid == service && running_pid() == Some(service))
}

/// Installe ou retire le service avec l'accord de l'utilisateur, demandé par l'UAC.
/// `program` est `volt-service.exe`. Attend la fin de l'opération.
pub fn change(program: &Path, install: bool) -> Result<()> {
    let file = wide_units(program.as_os_str().encode_wide().collect())?;
    let verb = wide("runas")?;
    let argument = wide(if install { "install" } else { "uninstall" })?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        ..Default::default()
    };
    let mut code = 1;
    // SAFETY: les chaînes se terminent par un zéro et vivent pendant l'appel ;
    // l'identifiant de processus reçu est fermé par `Handle`.
    unsafe {
        ShellExecuteExW(&mut info)?;
        let process = Handle(info.hProcess);
        WaitForSingleObject(process.0, INFINITE);
        GetExitCodeProcess(process.0, &mut code)?;
    }
    if code == 0 {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}

/// Vrai si l'utilisateur a refusé la demande de l'UAC.
pub fn was_cancelled(e: &Error) -> bool {
    e.code() == ERROR_CANCELLED.to_hresult()
}

/// Dossier protégé où vit le service. L'installer dans le dossier de Volt, que
/// l'utilisateur peut modifier, donnerait à n'importe quel programme un moyen de
/// devenir SYSTEM.
fn target() -> Result<PathBuf> {
    // SAFETY: la chaîne renvoyée est reprise et libérée par `take_string`.
    let base = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)? };
    Ok(PathBuf::from(crate::shell::take_string(base))
        .join("Volt Service")
        .join("volt-service.exe"))
}

/// Copie le programme en cours dans `Program Files`, puis installe et démarre le
/// service. Demande des droits d'administrateur.
pub fn install() -> Result<()> {
    let target = target()?;
    let current = std::env::current_exe().map_err(Error::from)?;
    // Ouvert avant tout, sans partage en écriture : le fichier copié est bien celui que
    // l'utilisateur vient d'autoriser, même si son dossier est modifiable.
    let mut source = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(&current)
        .map_err(Error::from)?;
    stop()?;
    if current != target {
        // `Program Files` donne au nouveau dossier des droits réservés aux
        // administrateurs.
        std::fs::create_dir_all(target.parent().unwrap_or(&target)).map_err(Error::from)?;
        let mut copy = File::create(&target).map_err(Error::from)?;
        std::io::copy(&mut source, &mut copy).map_err(Error::from)?;
        copy.sync_all().map_err(Error::from)?;
    }
    let (name, display) = (wide(NAME)?, wide(DISPLAY)?);
    // Entre guillemets : un chemin avec espaces resterait sinon ambigu.
    let mut command: Vec<u16> = vec![u16::from(b'"')];
    command.extend(target.as_os_str().encode_wide());
    command.push(u16::from(b'"'));
    let command = wide_units(command)?;
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    // Désactivé jusqu'à ce que toutes ses restrictions soient en place : une
    // installation interrompue ne laisse pas de service trop puissant.
    // SAFETY: chaînes terminées par un zéro, vivantes pendant l'appel.
    let created = unsafe {
        CreateServiceW(
            manager.0,
            PCWSTR(name.as_ptr()),
            PCWSTR(display.as_ptr()),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_DISABLED,
            SERVICE_ERROR_NORMAL,
            PCWSTR(command.as_ptr()),
            None,
            None,
            None,
            None,
            None,
        )
    };
    let (service, is_new) = match created {
        Err(e) if e.code() == ERROR_SERVICE_EXISTS.to_hresult() => {
            (open(SERVICE_ALL_ACCESS)?, false)
        }
        other => (Sc(other?), true),
    };
    let done = restrict_and_start(&service, &command);
    if done.is_err() && is_new {
        // SAFETY: `service` est ouvert avec le droit de suppression.
        let _ = unsafe { DeleteService(service.0) };
    }
    done
}

/// `command` est la ligne de commande du service, terminée par un zéro.
fn restrict_and_start(service: &Sc, command: &[u16]) -> Result<()> {
    let mut privileges: Vec<u16> = Vec::new();
    for p in PRIVILEGES {
        privileges.extend(wide(p)?);
    }
    privileges.push(0);
    let required = SERVICE_REQUIRED_PRIVILEGES_INFOW {
        pmszRequiredPrivileges: PWSTR(privileges.as_mut_ptr()),
    };
    // Jeton restreint en écriture : même détourné, le service ne peut presque rien
    // modifier sur la machine.
    let sid = SERVICE_SID_INFO {
        dwServiceSidType: SERVICE_SID_TYPE_RESTRICTED,
    };
    // Seul ce compte peut lire un volume.
    let account = wide("LocalSystem")?;
    // SAFETY: chaque structure correspond à la classe indiquée ; la liste de
    // privilèges se termine par deux zéros, les chaînes par un, et toutes vivent
    // pendant les appels.
    unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
            Some((&raw const required).cast()),
        )?;
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_SERVICE_SID_INFO,
            Some((&raw const sid).cast()),
        )?;
        // En dernier. Un service déjà présent retrouve aussi son programme et son
        // compte.
        ChangeServiceConfigW(
            service.0,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(command.as_ptr()),
            None,
            None,
            None,
            PCWSTR(account.as_ptr()),
            None,
            None,
        )?;
        StartServiceW(service.0, None)
    }
}

/// Arrête et retire le service et ses fichiers. Sans effet s'il n'est pas installé.
pub fn uninstall() -> Result<()> {
    stop()?;
    match open(SERVICE_ALL_ACCESS) {
        // SAFETY: `service` est ouvert avec le droit de suppression.
        Ok(service) => unsafe { DeleteService(service.0)? },
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {}
        Err(e) => return Err(e),
    }
    let target = target()?;
    if target.exists() {
        std::fs::remove_file(&target).map_err(Error::from)?;
    }
    if let Some(dir) = target.parent().filter(|d| d.exists()) {
        std::fs::remove_dir(dir).map_err(Error::from)?;
    }
    Ok(())
}

/// Arrête le service et attend la fin de son processus, pour que son fichier
/// puisse être remplacé ou supprimé.
fn stop() -> Result<()> {
    let service = match open(SERVICE_ALL_ACCESS) {
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Ok(()),
        other => other?,
    };
    let pid = status(&service)?.dwProcessId;
    // SAFETY: identifiant de processus fourni par le gestionnaire ; s'il a déjà
    // disparu, l'ouverture échoue et il n'y a rien à attendre.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
        .ok()
        .map(Handle);
    let mut ignored = SERVICE_STATUS::default();
    // SAFETY: `service` est ouvert et `ignored` valide pendant l'appel.
    match unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut ignored) } {
        Err(e) if e.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => return Ok(()),
        other => other?,
    }
    if let Some(process) = process {
        // SAFETY: `process` est ouvert avec le droit d'attendre.
        unsafe { WaitForSingleObject(process.0, 10_000) };
    }
    let start = Instant::now();
    while status(&service)?.dwCurrentState != SERVICE_STOPPED
        && start.elapsed() < Duration::from_secs(10)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

static BODY: OnceLock<fn()> = OnceLock::new();

/// Tourne comme service : `body` s'exécute jusqu'à la demande d'arrêt, qui termine
/// le processus. Échoue si le programme n'a pas été lancé par Windows comme service.
pub fn run(body: fn()) -> Result<()> {
    let _ = BODY.set(body);
    let mut name = wide(NAME)?;
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: la table se termine par une entrée vide et vit pendant tout l'appel,
    // qui ne revient qu'à l'arrêt du service.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
}

fn report(
    handle: SERVICE_STATUS_HANDLE,
    state: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE,
) {
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: SERVICE_ACCEPT_STOP,
        ..Default::default()
    };
    // SAFETY: `handle` vient de RegisterServiceCtrlHandlerExW et reste valide
    // jusqu'à la fin du processus.
    let _ = unsafe { SetServiceStatus(handle, &status) };
}

static STOP: OnceLock<mpsc::Sender<()>> = OnceLock::new();

/// Appelé par Windows sur un fil dédié.
unsafe extern "system" fn main(_count: u32, _args: *mut PWSTR) {
    let Ok(name) = wide(NAME) else { return };
    // SAFETY: `name` se termine par un zéro ; `control` a la signature attendue.
    let handle =
        unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(control), None) };
    let Ok(handle) = handle else { return };
    let (stop, stopped) = mpsc::channel();
    let _ = STOP.set(stop.clone());
    report(handle, SERVICE_RUNNING);
    std::thread::spawn(move || {
        if let Some(body) = BODY.get() {
            body();
        }
        let _ = stop.send(());
    });
    // Demande d'arrêt, ou fin inattendue. Le service ne modifie rien : il n'y a
    // aucun travail à terminer, et la fin du processus ferme ses connexions.
    let _ = stopped.recv();
    report(handle, SERVICE_STOPPED);
}

unsafe extern "system" fn control(
    code: u32,
    _kind: u32,
    _data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match code {
        SERVICE_CONTROL_STOP => {
            if let Some(stop) = STOP.get() {
                let _ = stop.send(());
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}
