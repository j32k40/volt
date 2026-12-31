//! Fenêtres ouvertes et programmes en cours.

use crate::Result;
use crate::handle::Handle;
use crate::window::Window;
use std::collections::BTreeMap;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, PostMessageW, SW_RESTORE, ShowWindow, SwitchToThisWindow,
    WM_CLOSE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

/// Fenêtre qu'Alt+Tab montrerait.
#[derive(Clone, Debug)]
pub struct Open {
    pub window: Window,
    pub title: String,
    /// Chemin du programme en WTF-8, vide s'il est inconnu.
    pub program: Vec<u8>,
}

/// De la plus récemment utilisée à la plus ancienne, sauf celles de Volt.
pub fn windows() -> Vec<Open> {
    extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` est le vecteur passé par `windows`, qui attend la fin de l'appel.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `add` ne garde pas l'adresse du vecteur, qui vit pendant tout l'appel.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut all as isize)) };
    all.into_iter().filter_map(describe).collect()
}

fn describe(hwnd: HWND) -> Option<Open> {
    let window = Window::from_raw(hwnd.0 as isize);
    if !window.is_visible() {
        return None;
    }
    let mut title = [0u16; 256];
    let mut pid = 0;
    // SAFETY: appels sans pointeur, sauf `title` et `pid`, valides pendant l'appel.
    let len = unsafe {
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|w| !w.is_invalid());
        let tool = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if owned || tool || pid == GetCurrentProcessId() {
            return None;
        }
        GetWindowTextW(hwnd, &mut title)
    };
    let title = String::from_utf16_lossy(&title[..usize::try_from(len).ok()?]);
    let program = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|p| path(&p));
    (!title.trim().is_empty()).then(|| Open {
        window,
        title,
        program: program.unwrap_or_default(),
    })
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Handle> {
    // SAFETY: appel sans pointeur.
    unsafe { OpenProcess(access, false, pid) }.map(Handle)
}

/// Chemin du programme, en WTF-8.
fn path(process: &Handle) -> Result<Vec<u8>> {
    let mut path = vec![0u16; 32_768];
    let mut len = path.len() as u32;
    // SAFETY: `len` donne la taille du tampon, valide pendant l'appel.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )?;
    }
    Ok(volt_core::wtf8::from_wide(&path[..len as usize]))
}

/// Met la fenêtre au premier plan, en la dépliant si elle est réduite.
pub fn switch_to(window: Window) {
    // SAFETY: appels sans pointeur, identifiant vérifié par Windows.
    unsafe {
        if IsIconic(window.hwnd()).as_bool() {
            let _ = ShowWindow(window.hwnd(), SW_RESTORE);
        }
        if !window.focus() {
            // Windows refuse parfois le premier plan à un programme qui ne l'a plus.
            SwitchToThisWindow(window.hwnd(), true);
        }
    }
}

/// Demande à la fenêtre de se fermer, comme sa croix : l'appli peut proposer d'enregistrer.
pub fn close(window: Window) -> Result<()> {
    // SAFETY: appel sans pointeur, identifiant vérifié par Windows.
    unsafe { PostMessageW(Some(window.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) }
}

/// Programmes de cette session que l'utilisateur peut arrêter, par nom, avec le numéro de
/// chacun de leurs processus.
pub fn programs() -> Result<BTreeMap<String, Vec<u32>>> {
    let session = |pid| {
        let mut session = 0;
        // SAFETY: `session` est valide pendant l'appel.
        let known = unsafe { ProcessIdToSessionId(pid, &mut session) };
        known.is_ok().then_some(session)
    };
    // SAFETY: appel sans argument.
    let own = unsafe { GetCurrentProcessId() };
    let mine = session(own);
    let mut all: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` annonce sa taille et reste valide pendant les appels.
    unsafe {
        let list = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut more = Process32FirstW(list.0, &mut entry);
        while more.is_ok() {
            let pid = entry.th32ProcessID;
            if pid != own && session(pid) == mine && open(pid, PROCESS_TERMINATE).is_ok() {
                all.entry(name(&entry.szExeFile)).or_default().push(pid);
            }
            more = Process32NextW(list.0, &mut entry);
        }
    }
    Ok(all)
}

fn name(units: &[u16]) -> String {
    let len = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..len])
}

/// Arrête aussitôt ces processus. Un numéro repris entre-temps par un autre programme est
/// laissé tranquille.
pub fn stop(program: &str, pids: &[u32]) -> Result<()> {
    let mut done = Err(E_ACCESSDENIED.into());
    for pid in pids {
        let stopped =
            open(*pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION).and_then(|process| {
                let path = path(&process)?;
                let path = String::from_utf8_lossy(&path);
                let same = path
                    .rsplit('\\')
                    .next()
                    .is_some_and(|n| n.eq_ignore_ascii_case(program));
                if !same {
                    return Ok(());
                }
                // SAFETY: le processus est ouvert avec le droit de l'arrêter.
                unsafe { TerminateProcess(process.0, 1) }
            });
        // Un processus enfant s'arrête souvent avec son parent : un seul succès suffit.
        if stopped.is_ok() || done.is_err() {
            done = stopped;
        }
    }
    done
}
