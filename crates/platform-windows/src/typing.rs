//! Suit la frappe dans toutes les applis, pour les raccourcis de texte.
//!
//! N'existe que si l'utilisateur a défini un raccourci. Volt reçoit une copie des touches
//! (« raw input ») : il ne peut ni les retarder, ni les retenir. Seul le mot en cours est
//! gardé, en mémoire.

use crate::Result;
use crate::input::{another_app_is_in_front, replace};
use crate::message::MessageWindow;
use volt_core::snippets::{Expander, TextShortcut, Typed};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx, VIRTUAL_KEY, VK_BACK,
    VK_CAPITAL, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MBUTTON, VK_MENU, VK_NUMLOCK, VK_PACKET,
    VK_RBUTTON, VK_RWIN, VK_SCROLL, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWKEYBOARD, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_PASSWORD, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowLongW, GetWindowThreadProcessId, RI_KEY_BREAK, WM_INPUT,
};

/// Suivi actif jusqu'à la destruction de cette valeur. Un seul par processus : détruire
/// l'ancien avant de créer le suivant.
pub struct Watcher(#[expect(dead_code, reason = "sa destruction arrête le suivi")] MessageWindow);

impl Watcher {
    pub fn start(shortcuts: Vec<TextShortcut>) -> Result<Self> {
        let window = MessageWindow::start("volt-typing", move |window| {
            let subscription = Subscription::new(window)?;
            let mut keyboard = Keyboard::new(shortcuts);
            Ok(move |message, data: LPARAM| {
                let _alive = &subscription;
                if message == WM_INPUT
                    && let Some(key) = read(HRAWINPUT(data.0 as *mut _))
                {
                    keyboard.receive(key);
                }
            })
        })?;
        Ok(Self(window))
    }
}

/// Copie des touches demandée à Windows, rendue à la destruction.
struct Subscription;

impl Subscription {
    fn new(window: HWND) -> Result<Self> {
        register(RAWINPUTDEVICE {
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: window,
            ..KEYBOARD
        })?;
        Ok(Self)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = register(RAWINPUTDEVICE {
            dwFlags: RIDEV_REMOVE,
            ..KEYBOARD
        });
    }
}

/// « Generic Desktop / Keyboard », selon la norme USB.
const KEYBOARD: RAWINPUTDEVICE = RAWINPUTDEVICE {
    usUsagePage: 1,
    usUsage: 6,
    dwFlags: windows::Win32::UI::Input::RAWINPUTDEVICE_FLAGS(0),
    hwndTarget: HWND(std::ptr::null_mut()),
};

fn register(device: RAWINPUTDEVICE) -> Result<()> {
    // SAFETY: tableau d'un élément, de la taille indiquée ; la fenêtre visée, s'il y en a
    // une, appartient à ce fil.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

fn read(input: HRAWINPUT) -> Option<RAWKEYBOARD> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let header = size_of::<RAWINPUTHEADER>() as u32;
    // SAFETY: `raw` a la taille annoncée et l'alignement requis ; `input` vient du message
    // en cours. L'union n'est lue que pour un clavier.
    unsafe {
        let got = GetRawInputData(
            input,
            RID_INPUT,
            Some((&raw mut raw).cast()),
            &mut size,
            header,
        );
        if got == u32::MAX || got < header || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
            return None;
        }
        Some(raw.data.keyboard)
    }
}

struct Keyboard {
    expander: Expander,
    shift: bool,
    ctrl: bool,
    alt: bool,
    win: bool,
    /// Champ qui a reçu la dernière touche.
    focus: isize,
}

impl Keyboard {
    fn new(shortcuts: Vec<TextShortcut>) -> Self {
        Self {
            expander: Expander::new(shortcuts),
            shift: false,
            ctrl: false,
            alt: false,
            win: false,
            focus: 0,
        }
    }

    fn receive(&mut self, key: RAWKEYBOARD) {
        let vk = VIRTUAL_KEY(key.VKey);
        let down = u32::from(key.Flags) & RI_KEY_BREAK == 0;
        let modifier = match vk {
            VK_SHIFT => Some(&mut self.shift),
            VK_CONTROL => Some(&mut self.ctrl),
            VK_MENU => Some(&mut self.alt),
            VK_LWIN | VK_RWIN => Some(&mut self.win),
            _ => None,
        };
        if let Some(modifier) = modifier {
            *modifier = down;
            return;
        }
        if !down || matches!(vk, VK_CAPITAL | VK_NUMLOCK | VK_SCROLL) {
            return;
        }
        let (focus, password) = focused_field();
        if focus != self.focus || clicked() {
            self.focus = focus;
            self.expander.typed(Typed::Elsewhere);
            // Une touche relâchée pendant que l'écran était verrouillé n'est pas signalée.
            self.shift &= is_down(VK_SHIFT);
            self.ctrl &= is_down(VK_CONTROL);
            self.alt &= is_down(VK_MENU);
            self.win &= is_down(VK_LWIN) || is_down(VK_RWIN);
        }
        if password || !another_app_is_in_front() {
            self.expander.typed(Typed::Elsewhere);
            return;
        }
        let typed = self.translate(vk, key.MakeCode);
        if let Some(found) = self.expander.typed(typed) {
            // Échoue dans une appli élevée : l'abréviation reste telle quelle.
            let _ = replace(found.erase, &found.text);
        }
    }

    fn translate(&self, vk: VIRTUAL_KEY, scan: u16) -> Typed {
        // AltGr est vu comme Ctrl+Alt. L'un sans l'autre est une commande.
        if self.win || self.ctrl != self.alt {
            return Typed::Elsewhere;
        }
        match vk {
            VK_BACK => return Typed::Backspace,
            // Texte envoyé par un programme, dont Volt lui-même.
            VK_PACKET => return Typed::Elsewhere,
            _ => {}
        }
        let mut state = [0u8; 256];
        for (vk, on) in [
            (VK_SHIFT, self.shift),
            (VK_CONTROL, self.ctrl),
            (VK_MENU, self.alt),
        ] {
            state[usize::from(vk.0)] = if on { 0x80 } else { 0 };
        }
        let mut text = [0u16; 8];
        /// Lire une touche sans changer l'état du clavier (accents en deux touches).
        const PEEK: u32 = 1 << 2;
        // SAFETY: tampons valides pendant l'appel ; les autres appels sont sans pointeur.
        let len = unsafe {
            state[usize::from(VK_CAPITAL.0)] = (GetKeyState(i32::from(VK_CAPITAL.0)) & 1) as u8;
            let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
            let (vk, scan) = (u32::from(vk.0), u32::from(scan));
            ToUnicodeEx(vk, scan, &state, &mut text, PEEK, Some(layout))
        };
        match len {
            0 => Typed::Elsewhere,
            1 => match char::from_u32(u32::from(text[0])) {
                // Entrée, Tab, Échap : le curseur est ailleurs.
                Some(c) if !c.is_control() => Typed::Char(c),
                _ => Typed::Elsewhere,
            },
            _ => Typed::Unknown,
        }
    }
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: appel sans pointeur.
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

/// Vrai si un bouton de la souris a été pressé depuis l'appel précédent : le curseur a pu
/// changer de place.
fn clicked() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .map(|button| {
            // SAFETY: appel sans pointeur.
            unsafe { GetAsyncKeyState(i32::from(button.0)) != 0 }
        })
        .contains(&true)
}

/// Champ qui a le clavier, et vrai si c'est un champ de mot de passe de Windows. Ceux des
/// pages web ne sont pas reconnaissables ainsi.
fn focused_field() -> (isize, bool) {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut class = [0u16; 32];
    // SAFETY: `info` a la taille annoncée ; le tampon de la classe porte sa longueur.
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        if GetGUIThreadInfo(thread, &mut info).is_err() {
            return (0, false);
        }
        let len = usize::try_from(GetClassNameW(info.hwndFocus, &mut class)).unwrap_or(0);
        let edit = String::from_utf16_lossy(&class[..len])
            .to_ascii_lowercase()
            .contains("edit");
        let hidden = GetWindowLongW(info.hwndFocus, GWL_STYLE) & ES_PASSWORD != 0;
        (info.hwndFocus.0 as isize, edit && hidden)
    }
}
