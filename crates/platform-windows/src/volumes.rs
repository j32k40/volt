//! Arrivée, départ et éjection des disques, reçus par une fenêtre cachée.

use crate::{Error, Result, wide};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, mpsc};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DBT_DEVICEARRIVAL, DBT_DEVICEQUERYREMOVE, DBT_DEVICEREMOVECOMPLETE,
    DBT_DEVTYP_HANDLE, DBT_DEVTYP_VOLUME, DEV_BROADCAST_HANDLE, DEV_BROADCAST_HDR,
    DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DispatchMessageW, GetMessageW, HDEVNOTIFY, MSG,
    RegisterClassW, RegisterDeviceNotificationW, UnregisterDeviceNotification, WINDOW_EX_STYLE,
    WM_DEVICECHANGE, WNDCLASSW, WS_POPUP,
};
use windows::core::PCWSTR;

type Changed = Box<dyn Fn() + Send>;
type Release = Box<dyn Fn() + Send>;

static LISTENERS: Mutex<Vec<Changed>> = Mutex::new(Vec::new());
/// Dossiers gardés ouverts.
static OPEN: Mutex<Vec<Open>> = Mutex::new(Vec::new());

struct Open {
    /// Propre à cette inscription. L'identifiant Windows, lui, est réutilisé dès qu'il est
    /// fermé : il peut déjà désigner le dossier d'une autre.
    number: u64,
    dir: isize,
    release: Release,
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Appelle `changed` quand un disque apparaît ou disparaît, jusqu'à la fin du
/// processus.
pub fn on_change(changed: impl Fn() + Send + 'static) -> Result<()> {
    window()?;
    lock(&LISTENERS).push(Box::new(changed));
    Ok(())
}

/// Tant que cette valeur existe, `release` est appelé quand l'utilisateur demande
/// l'éjection du disque qui contient `dir`, ou le retire sans prévenir. Il doit fermer `dir` avant de revenir :
/// sinon, Windows refuse l'éjection.
pub(crate) struct Ejectable {
    notification: HDEVNOTIFY,
    number: u64,
}

// SAFETY: une inscription est valable dans tout le processus.
unsafe impl Send for Ejectable {}

pub(crate) fn before_ejection(
    dir: HANDLE,
    release: impl Fn() + Send + 'static,
) -> Result<Ejectable> {
    let window = window()?;
    let filter = DEV_BROADCAST_HANDLE {
        dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32,
        dbch_devicetype: DBT_DEVTYP_HANDLE.0,
        dbch_handle: dir,
        ..Default::default()
    };
    // SAFETY: `filter` a la taille annoncée et vit pendant l'appel ; `dir` est ouvert.
    let notification = unsafe {
        RegisterDeviceNotificationW(
            HANDLE(window.0),
            (&raw const filter).cast(),
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )?
    };
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    lock(&OPEN).push(Open {
        number,
        dir: dir.0 as isize,
        release: Box::new(release),
    });
    Ok(Ejectable {
        notification,
        number,
    })
}

impl Drop for Ejectable {
    fn drop(&mut self) {
        lock(&OPEN).retain(|open| open.number != self.number);
        // SAFETY: inscription obtenue de Windows, annulée une seule fois.
        let _ = unsafe { UnregisterDeviceNotification(self.notification) };
    }
}

/// Une seule fenêtre pour tout le processus, sur son propre fil.
fn window() -> Result<HWND> {
    static WINDOW: OnceLock<std::result::Result<isize, i32>> = OnceLock::new();
    let start = || {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("volt-volumes".into())
            .spawn(move || {
                let created = create();
                let failed = created.is_err();
                let _ = tx.send(created.map(|w| w.0 as isize));
                if failed {
                    return;
                }
                let mut msg = MSG::default();
                // SAFETY: `msg` est valide ; la boucle s'arrête à la fin du
                // processus ou sur une erreur.
                unsafe {
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        DispatchMessageW(&msg);
                    }
                }
            })?;
        rx.recv().unwrap_or_else(|_| Err(Error::from_thread()))
    };
    match WINDOW.get_or_init(|| start().map_err(|e: Error| e.code().0)) {
        Ok(window) => Ok(HWND(*window as *mut _)),
        Err(code) => Err(windows::core::HRESULT(*code).into()),
    }
}

/// Fenêtre ordinaire mais jamais montrée : une fenêtre réservée aux messages ne
/// recevrait pas les annonces de disques.
fn create() -> Result<HWND> {
    let class = wide("Volt.Volumes")?;
    // SAFETY: les chaînes se terminent par un zéro et vivent pendant les appels ;
    // `on_message` a la signature attendue.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let info = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassW(&info) == 0 {
            return Err(Error::from_thread());
        }
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
    }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    what: WPARAM,
    data: LPARAM,
) -> LRESULT {
    let event = what.0 as u32;
    let known = [
        DBT_DEVICEARRIVAL,
        DBT_DEVICEREMOVECOMPLETE,
        DBT_DEVICEQUERYREMOVE,
    ];
    if message != WM_DEVICECHANGE || data.0 == 0 || !known.contains(&event) {
        // SAFETY: arguments reçus de Windows, transmis tels quels.
        return unsafe { DefWindowProcW(window, message, what, data) };
    }
    // SAFETY: pour ces trois événements, Windows donne l'adresse d'un en-tête valide
    // pendant l'appel.
    let kind = unsafe { (*(data.0 as *const DEV_BROADCAST_HDR)).dbch_devicetype };
    if event != DBT_DEVICEARRIVAL && kind == DBT_DEVTYP_HANDLE {
        // Éjection demandée, ou disque déjà retiré sans prévenir : la lecture en cours
        // ne se terminerait alors jamais d'elle-même.
        // SAFETY: ce type d'en-tête annonce une structure DEV_BROADCAST_HANDLE.
        let dir = unsafe { (*(data.0 as *const DEV_BROADCAST_HANDLE)).dbch_handle };
        for open in &*lock(&OPEN) {
            if open.dir == dir.0 as isize {
                (open.release)();
            }
        }
    } else if event != DBT_DEVICEQUERYREMOVE && kind == DBT_DEVTYP_VOLUME {
        for changed in &*lock(&LISTENERS) {
            changed();
        }
    }
    // Accord pour l'éjection.
    LRESULT(1)
}
