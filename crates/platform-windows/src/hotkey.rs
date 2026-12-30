//! Raccourci global, reçu sur un fil dédié.

use crate::Error;
use std::sync::mpsc;
use std::thread::JoinHandle;
use volt_core::hotkey::{Hotkey, Key};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_F1, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

const ID: i32 = 1;

#[derive(Debug)]
pub enum HotkeyError {
    /// Une autre appli utilise déjà ce raccourci.
    Taken,
    Other(Error),
}

/// Raccourci actif jusqu'à la destruction de cette valeur.
pub struct HotkeyListener {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    /// `pressed` est appelé sur le fil dédié à chaque appui.
    pub fn start(
        hotkey: Hotkey,
        mut pressed: impl FnMut() + Send + 'static,
    ) -> std::result::Result<Self, HotkeyError> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("volt-hotkey".into())
            .spawn(move || {
                let mut msg = MSG::default();
                // SAFETY: `msg` est valide pour l'appel ; celui-ci crée la file de
                // messages du fil, sans quoi WM_QUIT pourrait se perdre.
                let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
                let (modifiers, vk) = native(hotkey);
                // SAFETY: sans fenêtre, le raccourci est lié à ce fil.
                if let Err(e) = unsafe { RegisterHotKey(None, ID, modifiers, vk) } {
                    let _ = tx.send(Err(e));
                    return;
                }
                // SAFETY: appel sans argument ni précondition.
                let _ = tx.send(Ok(unsafe { GetCurrentThreadId() }));
                // SAFETY: `msg` est valide ; GetMessageW renvoie 0 sur WM_QUIT et
                // -1 en cas d'erreur, deux cas qui terminent la boucle.
                while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                    if msg.message == WM_HOTKEY {
                        pressed();
                    }
                }
                // SAFETY: enregistré plus haut par ce même fil.
                let _ = unsafe { UnregisterHotKey(None, ID) };
            })
            .map_err(|e| HotkeyError::Other(e.into()))?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() => {
                Err(HotkeyError::Taken)
            }
            Ok(Err(e)) => Err(HotkeyError::Other(e)),
            Err(_) => Err(HotkeyError::Other(Error::from_thread())),
        }
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        // SAFETY: le fil possède une file de messages (créée avant l'envoi de son
        // identifiant) et n'est pas terminé, puisqu'il n'a pas encore été rejoint.
        let sent = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (sent, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

fn native(h: Hotkey) -> (HOT_KEY_MODIFIERS, u32) {
    let mut m = MOD_NOREPEAT;
    for (on, flag) in [
        (h.ctrl, MOD_CONTROL),
        (h.alt, MOD_ALT),
        (h.shift, MOD_SHIFT),
        (h.win, MOD_WIN),
    ] {
        if on {
            m |= flag;
        }
    }
    let vk = match h.key {
        Key::Space => u32::from(VK_SPACE.0),
        // Les codes de A à Z et de 0 à 9 sont leurs codes ASCII.
        Key::Char(c) => u32::from(c),
        Key::F(n) => u32::from(VK_F1.0) + u32::from(n) - 1,
    };
    (m, vk)
}
