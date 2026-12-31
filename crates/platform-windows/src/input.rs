//! Frappes envoyées à l'appli au premier plan.

use crate::Result;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Temps laissé à Windows pour rendre le premier plan à l'appli précédente.
const FOCUS: Duration = Duration::from_secs(1);

/// Marque des frappes de Volt, pour ne pas les prendre pour celles de l'utilisateur.
pub(crate) const OURS: u32 = u32::from_be_bytes(*b"VOLT");

pub(crate) fn event(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Toutes ces frappes à la suite : aucune touche de l'utilisateur ne s'y mêle.
pub(crate) fn send(inputs: &[INPUT]) -> Result<()> {
    // SAFETY: `inputs` est un tableau valide d'éléments de la taille indiquée.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(E_FAIL.into())
    }
}

/// Appuie sur ces touches dans l'ordre, puis les relâche dans l'autre sens.
pub(crate) fn chord(keys: &[VIRTUAL_KEY]) -> Vec<INPUT> {
    let down = keys.iter().map(|k| event(*k, 0, Default::default()));
    let up = keys.iter().rev().map(|k| event(*k, 0, KEYEVENTF_KEYUP));
    down.chain(up).collect()
}

/// Presse puis relâche une touche.
pub(crate) fn press(key: VIRTUAL_KEY) -> Result<()> {
    send(&chord(&[key]))
}

/// Vrai si une touche qui change le sens des autres est tenue.
fn modifier_is_held() -> bool {
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(is_down)
}

pub(crate) fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: appel sans pointeur.
    unsafe { GetAsyncKeyState(i32::from(vk.0)) < 0 }
}

/// Efface `erase` caractères avant le curseur, puis saisit `text`.
///
/// Un saut de ligne devient Maj+Entrée : dans une messagerie, Entrée enverrait le message
/// à moitié écrit.
pub fn replace(erase: usize, text: &str) -> Result<()> {
    let mut inputs = Vec::new();
    for _ in 0..erase {
        inputs.extend(chord(&[VK_BACK]));
    }
    for c in text.chars() {
        if c == '\n' {
            inputs.extend(chord(&[VK_SHIFT, VK_RETURN]));
            continue;
        }
        for unit in c.encode_utf16(&mut [0; 2]) {
            for up in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
                inputs.push(event(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE | up));
            }
        }
    }
    for input in &mut inputs {
        // `event` ne construit que des entrées de type clavier.
        input.Anonymous.ki.dwExtraInfo = OURS as usize;
    }
    send(&inputs)
}

/// Colle le presse-papiers dans l'appli qui reprend le premier plan après la barre. Sans
/// effet si aucune ne le reprend, ou si une touche comme Maj reste tenue : le texte est
/// dans le presse-papiers.
pub fn paste() -> Result<()> {
    let start = Instant::now();
    while !another_app_is_in_front() || modifier_is_held() {
        if start.elapsed() > FOCUS {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    send(&chord(&[VK_CONTROL, VK_V]))
}

pub(crate) fn another_app_is_in_front() -> bool {
    let mut pid = 0;
    // SAFETY: appels sans précondition ; `pid` est valide pendant l'appel.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid != 0 && pid != GetCurrentProcessId()
    }
}
