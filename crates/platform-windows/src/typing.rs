//! Suit la frappe dans toutes les applis, pour les raccourcis de texte.
//!
//! N'existe que si l'utilisateur a défini un raccourci. Volt reçoit une copie des touches
//! (« raw input ») : il ne peut ni les retarder, ni les retenir. Seul le mot en cours est
//! gardé, en mémoire.

use crate::Result;
use crate::input::{OURS, another_app_is_in_front, is_down, replace};
use crate::message::MessageWindow;
use std::time::{Duration, Instant};
use volt_core::snippets::{Expander, TextShortcut, Typed, accented};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx, VIRTUAL_KEY, VK_BACK,
    VK_CAPITAL, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MBUTTON, VK_MENU, VK_NUMLOCK, VK_NUMPAD0,
    VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4, VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7, VK_NUMPAD8,
    VK_NUMPAD9, VK_PACKET, VK_RBUTTON, VK_RWIN, VK_SCROLL, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWKEYBOARD, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_PASSWORD, GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
    GetWindowLongW, GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, RI_KEY_BREAK,
    RI_KEY_E0, WM_INPUT,
};

/// Une touche comme Ctrl, pressée depuis moins longtemps, est encore tenue pour la lettre qui
/// la suit, même si Windows la dit déjà relâchée : Volt lit les frappes avec un léger retard.
const RECENT: Duration = Duration::from_secs(1);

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
                    keyboard.replace(window);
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
    /// Dernier appui sur l'une des quatre.
    modifier_at: Option<Instant>,
    /// Accent tapé, qui attend sa lettre.
    accent: Option<char>,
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
            modifier_at: None,
            accent: None,
            focus: 0,
        }
    }

    fn receive(&mut self, key: RAWKEYBOARD) {
        // Déjà pris en compte au moment du remplacement.
        if key.ExtraInformation == OURS {
            return;
        }
        let vk = numeric_pad(key);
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
            if down {
                self.modifier_at = Some(Instant::now());
            }
            return;
        }
        if !down || matches!(vk, VK_CAPITAL | VK_NUMLOCK | VK_SCROLL) {
            return;
        }
        let (focus, password) = focused_field();
        // Toujours consulté, même si le champ a changé : la touche suivante verrait sinon ce
        // clic, et couperait le mot en deux.
        let clicked = clicked();
        if focus != self.focus || clicked {
            self.focus = focus;
            self.accent = None;
            self.expander.press(Typed::Elsewhere);
            // Une touche relâchée pendant que l'écran était verrouillé n'est pas signalée.
            if self.modifier_at.is_none_or(|at| at.elapsed() > RECENT) {
                self.shift &= is_down(VK_SHIFT);
                self.ctrl &= is_down(VK_CONTROL);
                self.alt &= is_down(VK_MENU);
                self.win &= is_down(VK_LWIN) || is_down(VK_RWIN);
            }
        }
        if password || !another_app_is_in_front() {
            self.accent = None;
            self.expander.press(Typed::Elsewhere);
            return;
        }
        if let Some(typed) = self.translate(vk, key.MakeCode) {
            self.expander.press(typed);
        }
    }

    /// Écrit le texte attendu, s'il y en a un, quand plus aucune touche n'est tenue ni en
    /// attente. Le relâchement de la dernière ramène ici.
    fn replace(&mut self, window: HWND) {
        // Avec Ctrl, Retour arrière effacerait tout un mot. L'état suivi ici est à jour dès
        // le relâchement, contrairement à celui que donne Windows.
        let held = self.shift || self.ctrl || self.alt || self.win;
        if !self.expander.is_waiting() || held || more_keys(window) {
            return;
        }
        let same_field = focused_field().0 == self.focus && another_app_is_in_front();
        if let Some(found) = self.expander.take().filter(|_| same_field) {
            // Échoue dans une appli élevée : l'abréviation reste telle quelle.
            let _ = replace(found.erase, &found.text);
        }
    }

    /// `None` pour un accent dont la lettre est encore à venir.
    fn translate(&mut self, vk: VIRTUAL_KEY, scan: u16) -> Option<Typed> {
        let accent = self.accent.take();
        // AltGr est vu comme Ctrl+Alt. L'un sans l'autre est une commande.
        if self.win || self.ctrl != self.alt {
            return Some(Typed::Elsewhere);
        }
        match vk {
            // Efface l'accent en attente : on ne sait plus ce que contient le champ.
            VK_BACK if accent.is_some() => return Some(Typed::Unknown),
            VK_BACK => return Some(Typed::Backspace),
            // Texte envoyé par un programme, dont Volt lui-même.
            VK_PACKET => return Some(Typed::Elsewhere),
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
        let c = char::from_u32(u32::from(text[0])).filter(|c| !c.is_control());
        let typed = match (len, c, accent) {
            (..0, Some(c), None) => {
                self.accent = Some(c);
                return None;
            }
            // Accent suivi d'une espace : le signe seul.
            (1, Some(' '), Some(accent)) => Typed::Char(accent),
            (1, Some(c), Some(accent)) => accented(accent, c).map_or(Typed::Unknown, Typed::Char),
            (1, Some(c), None) => Typed::Char(c),
            // Entrée, Tab, Échap, flèches : le curseur est ailleurs.
            (0 | 1, ..) => Typed::Elsewhere,
            _ => Typed::Unknown,
        };
        Some(typed)
    }
}

/// Le pavé numérique donne parfois « Fin » au lieu de « 1 », même verrouillé : seule la
/// position de la touche les distingue.
fn numeric_pad(key: RAWKEYBOARD) -> VIRTUAL_KEY {
    const POSITIONS: [(u16, VIRTUAL_KEY); 10] = [
        (0x52, VK_NUMPAD0),
        (0x4F, VK_NUMPAD1),
        (0x50, VK_NUMPAD2),
        (0x51, VK_NUMPAD3),
        (0x4B, VK_NUMPAD4),
        (0x4C, VK_NUMPAD5),
        (0x4D, VK_NUMPAD6),
        (0x47, VK_NUMPAD7),
        (0x48, VK_NUMPAD8),
        (0x49, VK_NUMPAD9),
    ];
    let found = POSITIONS.iter().find(|(at, _)| *at == key.MakeCode);
    // SAFETY: appel sans pointeur.
    let locked = || unsafe { GetKeyState(i32::from(VK_NUMLOCK.0)) & 1 != 0 };
    match found {
        // Les flèches séparées ont la même position, avec cette marque en plus.
        // Un texte envoyé par un programme met son caractère à la place de la position.
        _ if key.VKey == VK_PACKET.0 => VK_PACKET,
        Some((_, digit)) if u32::from(key.Flags) & RI_KEY_E0 == 0 && locked() => *digit,
        _ => VIRTUAL_KEY(key.VKey),
    }
}

/// Vrai si d'autres touches ont été reçues et pas encore traitées.
fn more_keys(window: HWND) -> bool {
    let mut next = MSG::default();
    // SAFETY: `next` est valide ; le message reste dans la file.
    unsafe { PeekMessageW(&mut next, Some(window), WM_INPUT, WM_INPUT, PM_NOREMOVE) }.as_bool()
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
