//! Clavier, fenêtres et captures pour les tests de bout en bout. Compilé
//! uniquement avec la fonction `testing`, jamais dans le produit.

use crate::handle::Handle;
use crate::input::{chord, event, send};
use crate::window::Window;
use crate::{Result, wide};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use volt_core::hotkey::{Hotkey, Key};
use windows::Win32::Foundation::{E_FAIL, HANDLE, HGLOBAL, HWND, RECT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetPixel, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::Security::{
    ImpersonateLoggedOnUser, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LogonUserW,
    RevertToSelf,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY, VK_F1, VK_LWIN, VK_MENU, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowTextW, SetCursorPos,
};
use windows::core::{PCWSTR, PWSTR};

pub use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_1, VK_B, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_UP,
};

pub fn press(vk: VIRTUAL_KEY) -> Result<()> {
    send(&chord(&[vk]))
}

/// Attend que Windows ait composé l'image suivante.
pub fn wait_for_frame() -> Result<()> {
    // SAFETY: appel sans pointeur.
    unsafe { DwmFlush() }
}

pub fn press_hotkey(h: Hotkey) -> Result<()> {
    let mut keys = Vec::new();
    for (on, vk) in [
        (h.ctrl, VK_CONTROL),
        (h.alt, VK_MENU),
        (h.shift, VK_SHIFT),
        (h.win, VK_LWIN),
    ] {
        if on {
            keys.push(vk);
        }
    }
    keys.push(match h.key {
        Key::Space => VK_SPACE,
        Key::Char(c) => VIRTUAL_KEY(c as u16),
        Key::F(n) => VIRTUAL_KEY(VK_F1.0 + u16::from(n) - 1),
    });
    send(&chord(&keys))
}

/// Presse les vraies touches de ces lettres minuscules et espaces.
pub fn press_letters(text: &str) -> Result<()> {
    for c in text.to_ascii_uppercase().bytes() {
        press(VIRTUAL_KEY(u16::from(c)))?;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    Ok(())
}

/// Clic gauche à cette position de l'écran.
pub fn click(x: i32, y: i32) -> Result<()> {
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    // SAFETY: appel sans pointeur.
    unsafe { SetCursorPos(x, y)? };
    send(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)])
}

/// Presse des touches tenues en même temps, comme Maj et une lettre.
pub fn press_together(keys: &[VIRTUAL_KEY]) -> Result<()> {
    send(&chord(keys))
}

/// Saisit du texte Unicode, accents compris.
pub fn type_text(text: &str) -> Result<()> {
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|u| {
            [
                event(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE),
                event(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ]
        })
        .collect();
    send(&inputs)
}

/// Texte du presse-papiers, vide s'il est occupé ou contient autre chose.
pub fn clipboard_text() -> String {
    // SAFETY: le bloc appartient au presse-papiers, reste ouvert et verrouillé
    // pendant la copie, et contient une chaîne terminée par un zéro
    // (CF_UNICODETEXT).
    unsafe {
        // Une autre appli, dont Volt, peut le tenir un court instant.
        let opened = (0..50).any(|_| {
            let open = OpenClipboard(None).is_ok();
            if !open {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            open
        });
        if !opened {
            return String::new();
        }
        let mut text = String::new();
        if let Ok(data) = GetClipboardData(u32::from(CF_UNICODETEXT.0)) {
            let block = HGLOBAL(data.0);
            let start = GlobalLock(block);
            if !start.is_null() {
                text = String::from_utf16_lossy(PWSTR(start.cast()).as_wide());
                let _ = GlobalUnlock(block);
            }
        }
        let _ = CloseClipboard();
        text
    }
}

pub fn find_window(title: &str) -> Option<Window> {
    let title = wide(title).ok()?;
    // SAFETY: `title` se termine par un zéro et vit pendant l'appel.
    let hwnd = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) }.ok()?;
    Some(Window::from_raw(hwnd.0 as isize))
}

pub fn foreground() -> Window {
    // SAFETY: appel sans précondition.
    Window::from_raw(unsafe { GetForegroundWindow() }.0 as isize)
}

pub fn foreground_title() -> String {
    let mut text = [0u16; 256];
    // SAFETY: le tampon et sa longueur sont transmis ensemble ; la valeur
    // renvoyée est le nombre d'unités écrites.
    let len = unsafe { GetWindowTextW(GetForegroundWindow(), &mut text) };
    String::from_utf16_lossy(&text[..usize::try_from(len).unwrap_or(0)])
}

pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Window {
    pub fn rect(self) -> Result<RECT> {
        let mut r = RECT::default();
        // SAFETY: `r` est valide pendant l'appel, l'identifiant est vérifié par Windows.
        unsafe { GetWindowRect(HWND(self.raw() as *mut _), &mut r)? };
        Ok(r)
    }

    /// Couleur (0xBBGGRR) réellement affichée à cette position de la fenêtre.
    pub fn pixel_on_screen(self, dx: i32, dy: i32) -> Result<u32> {
        let r = self.rect()?;
        // SAFETY: le contexte d'écran est rendu après la lecture.
        unsafe {
            let dc = GetDC(None);
            let color = GetPixel(dc, r.left + dx, r.top + dy);
            ReleaseDC(None, dc);
            Ok(color.0)
        }
    }

    /// Ce que l'écran affiche à l'emplacement de la fenêtre.
    pub fn capture(self) -> Result<Capture> {
        let r = self.rect()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut rgba = vec![0u8; usize::try_from(w * h * 4).map_err(|_| E_FAIL)?];
        // SAFETY: `rgba` a la taille décrite par `info` ; le bitmap est désélectionné
        // avant lecture, et tous les objets GDI créés ici sont libérés.
        let lines = unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let previous = SelectObject(memory, bitmap.into());
            let copied = BitBlt(memory, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY);
            SelectObject(memory, previous);
            let lines = GetDIBits(
                memory,
                bitmap,
                0,
                h as u32,
                Some(rgba.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            copied?;
            lines
        };
        if lines != h {
            return Err(E_FAIL.into());
        }
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Ok(Capture {
            width: w as u32,
            height: h as u32,
            rgba,
        })
    }
}

/// Identité d'un compte d'essai sur ce fil, jusqu'à la destruction de la valeur.
pub struct LoggedOn {
    _token: Handle,
    /// Ni Send, ni Sync : l'identité est celle du fil.
    _thread: std::marker::PhantomData<*const ()>,
}

pub fn log_on(account: &str, password: &str) -> Result<LoggedOn> {
    let (account, domain, password) = (wide(account)?, wide(".")?, wide(password)?);
    let mut token = HANDLE::default();
    // SAFETY: chaînes terminées par un zéro ; le jeton reçu est fermé par `Handle`
    // et l'identité est rendue par Drop.
    unsafe {
        LogonUserW(
            PCWSTR(account.as_ptr()),
            PCWSTR(domain.as_ptr()),
            PCWSTR(password.as_ptr()),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )?;
        let token = Handle(token);
        ImpersonateLoggedOnUser(token.0)?;
        Ok(LoggedOn {
            _token: token,
            _thread: std::marker::PhantomData,
        })
    }
}

impl Drop for LoggedOn {
    fn drop(&mut self) {
        // SAFETY: appel sans argument, sur le fil qui a pris l'identité.
        if unsafe { RevertToSelf() }.is_err() {
            std::process::abort();
        }
    }
}

/// Numéro NTFS d'un dossier, tel que le journal le note.
pub fn file_id(dir: &std::path::Path) -> Result<u64> {
    let dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(dir)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `dir` est ouvert et `info` valide pendant l'appel.
    unsafe { GetFileInformationByHandle(HANDLE(dir.as_raw_handle()), &mut info)? };
    Ok(u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow))
}

/// Mot de passe d'un compte d'essai, conforme aux règles de complexité.
pub fn random_password() -> Result<String> {
    // SAFETY: appel sans pointeur en entrée.
    let id = unsafe { CoCreateGuid()? };
    // Au-delà de 14 caractères, `net user` demande une confirmation.
    Ok(format!("Aa1!{:08x}", id.data1))
}
