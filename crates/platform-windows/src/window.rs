//! Placement et focus de la barre.

use crate::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, IsWindow, IsWindowVisible,
    SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

/// Fenêtre désignée par sa valeur numérique. Un identifiant périmé ne provoque
/// qu'une erreur : Windows le vérifie à chaque appel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window(isize);

/// Écran où se trouve le pointeur, en pixels physiques.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
}

impl Window {
    pub fn from_raw(handle: isize) -> Self {
        Self(handle)
    }

    pub fn raw(self) -> isize {
        self.0
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    /// Retire la barre de la barre des tâches et d'Alt+Tab, sans animation
    /// d'ouverture, coins arrondis.
    pub fn style_as_bar(self) -> Result<()> {
        // SAFETY: Windows valide l'identifiant ; aucun pointeur n'est transmis.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE);
            let style = (style & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
            SetWindowLongPtrW(self.hwnd(), GWL_EXSTYLE, style);
        }
        let (instant, round) = (windows::core::BOOL::from(true), DWMWCP_ROUND);
        // SAFETY: les deux valeurs restent valides pendant les appels et les tailles
        // sont les leurs. Les coins arrondis n'existent pas sous Windows 10 : l'échec
        // y est normal.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const instant).cast(),
                size_of_val(&instant) as u32,
            )?;
            let _ = DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast(),
                size_of_val(&round) as u32,
            );
        }
        Ok(())
    }

    /// Demande le focus clavier. Windows peut refuser : le résultat est vérifié.
    pub fn focus(self) -> bool {
        // SAFETY: appels sans pointeur, identifiant vérifié par Windows.
        unsafe {
            let _ = SetForegroundWindow(self.hwnd());
        }
        self.has_focus()
    }

    pub fn has_focus(self) -> bool {
        // SAFETY: appel sans argument.
        unsafe { GetForegroundWindow() == self.hwnd() }
    }

    /// Masque la fenêtre sans perdre son dessin : Windows continue de la composer,
    /// mais ne la montre pas et ne lui envoie aucun clic.
    fn cloak(self, hidden: bool) -> Result<()> {
        let hidden = windows::core::BOOL::from(hidden);
        // SAFETY: la valeur reste valide pendant l'appel et la taille est la sienne.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_CLOAK,
                (&raw const hidden).cast(),
                size_of_val(&hidden) as u32,
            )
        }
    }

    fn is_cloaked(self) -> bool {
        let mut why = 0u32;
        // SAFETY: `why` reste valide pendant l'appel et la taille est la sienne.
        let read = unsafe {
            DwmGetWindowAttribute(
                self.hwnd(),
                DWMWA_CLOAKED,
                (&raw mut why).cast(),
                size_of_val(&why) as u32,
            )
        };
        read.is_ok() && why != 0
    }

    /// Fait disparaître la fenêtre ; Windows rend le premier plan à la précédente.
    pub fn conceal(self) {
        let _ = self.cloak(true);
        // SAFETY: appel sans pointeur, identifiant vérifié par Windows.
        let _ = unsafe { ShowWindow(self.hwnd(), SW_HIDE) };
    }

    /// Après `conceal` : la fenêtre se redessine sans être montrée, pour que `reveal`
    /// n'ait plus rien à attendre.
    pub fn redraw_concealed(self) {
        if self.cloak(true).is_ok() {
            // SAFETY: appel sans pointeur, identifiant vérifié par Windows.
            let _ = unsafe { ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE) };
        }
    }

    /// Montre la fenêtre et demande le focus clavier.
    pub fn reveal(self) -> bool {
        let _ = self.cloak(false);
        // SAFETY: appel sans pointeur, identifiant vérifié par Windows. Sans effet si
        // la fenêtre n'était que masquée.
        let _ = unsafe { ShowWindow(self.hwnd(), SW_SHOW) };
        self.focus()
    }

    /// Montre la fenêtre sans prendre le clavier à l'appli en cours.
    pub fn reveal_quietly(self) {
        let _ = self.cloak(false);
        // SAFETY: appel sans pointeur, identifiant vérifié par Windows.
        let _ = unsafe { ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE) };
    }

    pub fn is_visible(self) -> bool {
        // SAFETY: appels sans pointeur, identifiant vérifié par Windows.
        let shown = unsafe {
            IsWindow(Some(self.hwnd())).as_bool() && IsWindowVisible(self.hwnd()).as_bool()
        };
        shown && !self.is_cloaked()
    }
}

pub fn screen_at_cursor() -> Result<Screen> {
    let mut at = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi_x, mut dpi_y) = (96, 96);
    // SAFETY: tous les pointeurs visent des variables locales de la bonne taille,
    // et `cbSize` est renseigné comme l'exige GetMonitorInfoW.
    unsafe {
        // Sans position connue (session verrouillée), l'écran principal convient.
        let _ = GetCursorPos(&mut at);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    let area = info.rcWork;
    Ok(Screen {
        x: area.left,
        y: area.top,
        width: area.right - area.left,
        height: area.bottom - area.top,
        scale: dpi_x as f32 / 96.0,
    })
}
