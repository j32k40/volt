//! Fenêtre invisible qui reçoit des messages de Windows, sur son propre fil.

use crate::{Error, Result, wide};
use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE,
    WM_DESTROY, WNDCLASSW,
};
use windows::core::PCWSTR;

type Handler = Box<dyn FnMut(u32, LPARAM)>;

thread_local! {
    /// Un fil n'a qu'une fenêtre.
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// Fenêtre fermée, et fil terminé, à la destruction de cette valeur.
pub(crate) struct MessageWindow {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl MessageWindow {
    /// `setup` reçoit la fenêtre, sur son fil, et renvoie de quoi traiter ses messages.
    pub(crate) fn start<H: FnMut(u32, LPARAM) + 'static>(
        name: &str,
        setup: impl FnOnce(HWND) -> Result<H> + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let run = move || {
            let ready = create().and_then(|window| {
                HANDLER.set(Some(Box::new(setup(window)?)));
                Ok(window.0 as isize)
            });
            let failed = ready.is_err();
            let _ = tx.send(ready);
            if failed {
                return;
            }
            let mut msg = MSG::default();
            // SAFETY: `msg` est valide ; la boucle s'arrête sur WM_QUIT, envoyé quand la
            // fenêtre est détruite, ou sur une erreur.
            unsafe {
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
            }
            HANDLER.take();
        };
        let thread = std::thread::Builder::new().name(name.into()).spawn(run)?;
        let window = rx.recv().unwrap_or_else(|_| Err(Error::from_thread()))?;
        Ok(Self {
            window,
            thread: Some(thread),
        })
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        let window = HWND(self.window as *mut _);
        // SAFETY: appel sans pointeur ; la fenêtre vit tant que son fil n'est pas rejoint.
        let sent = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (sent, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

fn create() -> Result<HWND> {
    let class = wide("Volt.Messages")?;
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
            let e = Error::from_thread();
            // Une autre fenêtre de ce genre existe déjà : la classe est la même.
            if e.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(e);
            }
        }
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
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
    if message == WM_DESTROY {
        // SAFETY: appel sans pointeur, sur le fil de la fenêtre.
        unsafe { PostQuitMessage(0) };
    }
    HANDLER.with(|handler| {
        // Déjà pris si Windows envoie un message pendant le traitement d'un autre.
        if let Ok(mut handler) = handler.try_borrow_mut()
            && let Some(handler) = &mut *handler
        {
            handler(message, data);
        }
    });
    // SAFETY: arguments reçus de Windows, transmis tels quels.
    unsafe { DefWindowProcW(window, message, what, data) }
}
