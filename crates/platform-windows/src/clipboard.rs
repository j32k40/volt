//! Lecture, écriture et suivi du presse-papiers.

use crate::handle::Handle;
use crate::message::MessageWindow;
use crate::{Result, wide, wide_units};
use windows::Win32::Foundation::{E_INVALIDARG, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardOwner, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WM_CLIPBOARDUPDATE};
use windows::core::{PCWSTR, PWSTR};

/// Marques posées par les gestionnaires de mots de passe : ne pas retenir ce contenu.
const KEEP_OUT: &[&str] = &[
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
];
/// Contient un zéro si l'appli refuse que Windows lui-même retienne ce contenu.
const MAY_KEEP: &str = "CanIncludeInClipboardHistory";

/// Début du nom des programmes dont rien n'est retenu, même sans marque.
const VAULTS: &[&str] = &[
    "1password",
    "authy",
    "bitwarden",
    "credentialui",
    "dashlane",
    "enpass",
    "keepass",
    "keeper",
    "lastpass",
    "nordpass",
    "proton pass",
    "protonpass",
    "pwsafe",
    "roboform",
    "winauth",
];

/// Presse-papiers ouvert par ce fil, refermé automatiquement.
struct Clipboard;

impl Clipboard {
    /// Une autre appli peut le tenir un court instant.
    fn open(owner: Option<HWND>) -> Result<Self> {
        let mut tries = 0;
        loop {
            // SAFETY: appel sans pointeur.
            match unsafe { OpenClipboard(owner) } {
                Err(_) if tries < 20 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                other => return other.map(|()| Self),
            }
        }
    }

    fn units(&self, format: u32, max: usize) -> Option<Vec<u16>> {
        let bytes = self.bytes(format, 2 * max)?;
        let pairs = bytes.as_chunks::<2>().0;
        Some(pairs.iter().map(|p| u16::from_le_bytes(*p)).collect())
    }

    /// Contenu d'un format fait d'un bloc de mémoire. `None` s'il est absent ou plus long
    /// que `max`.
    fn bytes(&self, format: u32, max: usize) -> Option<Vec<u8>> {
        // SAFETY: le presse-papiers est ouvert, donc le bloc reste valide jusqu'à la fin de
        // cette fonction. Seuls les octets que Windows dit alloués sont lus.
        unsafe {
            let block = HGLOBAL(GetClipboardData(format).ok()?.0);
            let len = GlobalSize(block);
            if len > max {
                return None;
            }
            let start = GlobalLock(block);
            if start.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(start.cast::<u8>(), len).to_vec();
            let _ = GlobalUnlock(block);
            Some(bytes)
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: ouvert par ce fil.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Place un texte (UTF-16 sans perte) dans le presse-papiers.
pub fn copy(text: &[u8]) -> Result<()> {
    let units = volt_core::wtf8::to_wide(text).ok_or(E_INVALIDARG)?;
    let units = wide_units(units)?;
    put(&[(u32::from(CF_UNICODETEXT.0), &units)])
}

/// Copie un mot de passe : ni Windows ni les historiques qui respectent ces marques ne le
/// retiennent.
pub fn copy_secret(text: &str) -> Result<()> {
    let text = wide(text)?;
    let mut contents: Vec<(u32, &[u16])> = vec![(u32::from(CF_UNICODETEXT.0), &text)];
    for mark in KEEP_OUT.iter().chain([&MAY_KEEP]) {
        contents.push((format(mark)?, &[0, 0]));
    }
    put(&contents)
}

/// Remplace le contenu du presse-papiers par ces formats.
fn put(contents: &[(u32, &[u16])]) -> Result<()> {
    let open = Clipboard::open(None)?;
    fill(&open, contents)
}

fn fill(_open: &Clipboard, contents: &[(u32, &[u16])]) -> Result<()> {
    // SAFETY: le presse-papiers est ouvert par ce fil.
    unsafe { EmptyClipboard()? };
    for (format, units) in contents {
        // SAFETY: le bloc alloué a exactement la taille copiée ; il est déverrouillé avant
        // SetClipboardData, qui en devient propriétaire seulement en cas de succès.
        unsafe {
            let block: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size_of_val(*units))?;
            let target = GlobalLock(block);
            let done = if target.is_null() {
                Err(crate::Error::from_thread())
            } else {
                std::ptr::copy_nonoverlapping(units.as_ptr(), target.cast(), units.len());
                let _ = GlobalUnlock(block);
                SetClipboardData(*format, Some(HANDLE(block.0)))
            };
            if done.is_err() {
                let _ = GlobalFree(Some(block));
            }
            done?;
        }
    }
    Ok(())
}

/// Copie un texte avec une marque, comme un gestionnaire de mots de passe.
#[cfg(feature = "testing")]
pub fn copy_marked(text: &str, mark: &str) -> Result<()> {
    let text = wide(text)?;
    put(&[
        (u32::from(CF_UNICODETEXT.0), &text),
        (format(mark)?, &[0, 0]),
    ])
}

/// Copie une image comme le fait l'outil Capture d'écran.
#[cfg(feature = "testing")]
pub fn copy_image(image: &crate::testing::Capture) -> Result<()> {
    let mut dib = Vec::new();
    dib.extend(40u32.to_le_bytes());
    dib.extend(image.width.to_le_bytes());
    dib.extend(image.height.to_le_bytes());
    // Un plan, 32 bits par pixel, puis des valeurs par défaut.
    dib.extend([1, 0, 32, 0]);
    dib.resize(40, 0);
    // De bas en haut, en bleu, vert, rouge.
    for line in image.rgba.chunks_exact(4 * image.width as usize).rev() {
        for [r, g, b, a] in line.as_chunks::<4>().0 {
            dib.extend([b, g, r, a]);
        }
    }
    let units = dib
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes(*p));
    put(&[(u32::from(CF_DIB.0), &units.collect::<Vec<_>>())])
}

pub enum Copied {
    Image(Image),
    TooBig,
    /// Autre chose qu'une image, ou rien.
    Other,
}

/// Image copiée par l'utilisateur.
pub struct Image {
    /// Fichier BMP.
    pub file: Vec<u8>,
    /// Change à chaque nouvelle copie, dans n'importe quelle appli.
    sequence: u32,
    /// L'appli qui l'a copiée demande de ne pas la retenir.
    private: bool,
}

/// Image du presse-papiers, d'au plus `max` octets environ.
pub fn image(max: usize) -> Result<Copied> {
    let marks = Marks::new()?;
    let open = Clipboard::open(None)?;
    let dib = u32::from(CF_DIB.0);
    if !has(dib) {
        return Ok(Copied::Other);
    }
    let Some(dib) = open.bytes(dib, max) else {
        return Ok(Copied::TooBig);
    };
    Ok(match volt_core::bitmap::to_bmp(&dib) {
        Some(file) => Copied::Image(Image {
            file,
            // SAFETY: appel sans précondition.
            sequence: unsafe { GetClipboardSequenceNumber() },
            private: marks.keep_out(&open),
        }),
        None => Copied::Other,
    })
}

/// Remplace cette image par son texte. Sans effet, et renvoie faux, si autre chose a été
/// copié depuis.
pub fn replace_image(image: &Image, text: &str) -> Result<bool> {
    let units = wide(text)?;
    let mark = format(KEEP_OUT[0])?;
    let mut contents: Vec<(u32, &[u16])> = vec![(u32::from(CF_UNICODETEXT.0), &units)];
    if image.private {
        contents.push((mark, &[0, 0]));
    }
    let open = Clipboard::open(None)?;
    // SAFETY: appel sans précondition. Le presse-papiers est ouvert : rien ne peut y être
    // copié entre cette vérification et l'écriture.
    if unsafe { GetClipboardSequenceNumber() } != image.sequence {
        return Ok(false);
    }
    fill(&open, &contents).map(|()| true)
}

fn has(format: u32) -> bool {
    // SAFETY: appel sans pointeur.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Marques qui demandent de ne pas retenir une copie.
struct Marks {
    keep_out: Vec<u32>,
    may_keep: u32,
}

impl Marks {
    fn new() -> Result<Self> {
        Ok(Self {
            keep_out: KEEP_OUT
                .iter()
                .map(|name| format(name))
                .collect::<Result<_>>()?,
            may_keep: format(MAY_KEEP)?,
        })
    }

    /// Vrai aussi pour un gestionnaire de mots de passe connu, même sans marque.
    fn keep_out(&self, open: &Clipboard) -> bool {
        // Illisible : dans le doute, rien n'est retenu.
        let refused = || {
            let value = open.units(self.may_keep, 64);
            value.is_none_or(|units| units.iter().all(|u| *u == 0))
        };
        self.keep_out.iter().any(|f| has(*f))
            || (has(self.may_keep) && refused())
            || owner().is_some_and(|name| VAULTS.iter().any(|v| name.starts_with(v)))
    }
}

/// Suit le presse-papiers jusqu'à la destruction de cette valeur.
pub struct Watcher(#[expect(dead_code, reason = "sa destruction arrête le suivi")] MessageWindow);

impl Watcher {
    /// `copied` reçoit chaque nouveau texte d'au plus `max` unités UTF-16, sauf si l'appli
    /// qui l'a copié demande de ne pas le retenir ou garde des mots de passe.
    pub fn start(max: usize, copied: impl Fn(String) + Send + 'static) -> Result<Self> {
        let window = MessageWindow::start("volt-clipboard", move |window| {
            let marks = Marks::new()?;
            // SAFETY: la fenêtre existe ; Windows retire l'inscription à sa destruction.
            unsafe { AddClipboardFormatListener(window)? };
            Ok(move |message, _| {
                if message == WM_CLIPBOARDUPDATE
                    && let Some(text) = read(window, max, &marks)
                {
                    copied(text);
                }
            })
        })?;
        Ok(Self(window))
    }
}

fn format(name: &str) -> Result<u32> {
    let name = wide(name)?;
    // SAFETY: `name` se termine par un zéro et vit pendant l'appel.
    match unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) } {
        0 => Err(crate::Error::from_thread()),
        format => Ok(format),
    }
}

fn read(window: HWND, max: usize, marks: &Marks) -> Option<String> {
    let open = Clipboard::open(Some(window)).ok()?;
    if !has(u32::from(CF_UNICODETEXT.0)) || marks.keep_out(&open) {
        return None;
    }
    let units = open.units(u32::from(CF_UNICODETEXT.0), max)?;
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    Some(String::from_utf16_lossy(&units[..end]))
}

/// Nom de fichier, en minuscules, du programme qui a rempli le presse-papiers, s'il est connu.
fn owner() -> Option<String> {
    let mut pid = 0;
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: `pid` est valide pendant l'appel ; le tampon et sa taille vont ensemble, et
    // `len` reçoit le nombre d'unités écrites. Le processus est fermé par `Handle`.
    unsafe {
        GetWindowThreadProcessId(GetClipboardOwner().ok()?, Some(&mut pid));
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let name = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, name, &mut len).ok()?;
    }
    let path = String::from_utf16_lossy(&path[..len as usize]).to_lowercase();
    path.rsplit('\\').next().map(str::to_owned)
}
