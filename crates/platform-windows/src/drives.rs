//! Disques locaux et surveillance de leurs changements.

use crate::handle::Handle;
use crate::{Error, Result, volumes, wide};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;
use volt_core::files::Change;
use windows::Win32::Foundation::{ERROR_NOTIFY_ENUM_DIR, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ACTION, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED, FILE_ACTION_REMOVED,
    FILE_ACTION_RENAMED_NEW_NAME, FILE_ACTION_RENAMED_OLD_NAME, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetLogicalDrives, OPEN_EXISTING,
    ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::PCWSTR;

/// Ce qui déclenche un événement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Watch {
    /// Créations, suppressions et renommages.
    Names,
    /// Les mêmes, plus les modifications de contenu.
    Contents,
}

/// Tampon des disques locaux, en mots de 4 octets : 256 Kio, pour qu'une rafale ne le
/// remplisse pas.
const LOCAL_BUFFER: usize = 64 * 1024;
/// 64 Kio : maximum accepté pour un dossier du réseau.
const FOLDER_BUFFER: usize = 16 * 1024;
const DRIVE_FIXED: u32 = 3;

/// Racines des disques fixes : « C:\ », « D:\ »…
pub fn local() -> Vec<PathBuf> {
    // SAFETY: appel sans argument.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|n| mask & (1 << n) != 0)
        .map(|n| format!("{}:\\", char::from(b'A' + n)))
        .filter(|root| {
            wide(root).is_ok_and(|r| {
                // SAFETY: `r` se termine par un zéro et vit pendant l'appel.
                unsafe { GetDriveTypeW(PCWSTR(r.as_ptr())) == DRIVE_FIXED }
            })
        })
        .map(PathBuf::from)
        .collect()
}

pub enum Event {
    Changes(Vec<Change>),
    /// Trop de changements d'un coup : certains sont perdus, tout est à relire.
    Overflow,
    /// La surveillance s'est arrêtée : disque retiré, ou erreur.
    Lost,
    /// La surveillance s'est arrêtée pour laisser l'utilisateur éjecter le disque.
    /// La reprendre aussitôt empêcherait l'éjection.
    Released,
}

/// Surveillance active jusqu'à la destruction de cette valeur.
pub struct Watcher {
    /// Absent si Windows n'a pas pu l'inscrire : l'éjection peut alors être refusée.
    _ejectable: Option<volumes::Ejectable>,
    stop: Arc<Handle>,
    thread: Option<JoinHandle<()>>,
}

fn event() -> Result<Handle> {
    // SAFETY: événement anonyme à réarmement manuel, sans pointeur.
    unsafe { CreateEventW(None, true, false, None) }.map(Handle)
}

/// Quand cette fonction réussit, tout changement ultérieur sera signalé : c'est
/// ce qui permet de surveiller d'abord, puis de parcourir sans rien manquer.
pub fn watch(
    root: &Path,
    what: Watch,
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> Result<Watcher> {
    let mut name: Vec<u16> = root.as_os_str().encode_wide().collect();
    name.push(0);
    // SAFETY: `name` se termine par un zéro ; l'identifiant obtenu est fermé par
    // `Handle`. BACKUP_SEMANTICS est nécessaire pour ouvrir un dossier.
    let dir = Handle(unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )?
    });
    let stop = Arc::new(event()?);
    let mut reader = Reader {
        dir,
        done: event()?,
        root: root.to_owned(),
        buffer: vec![
            0;
            match what {
                Watch::Names => LOCAL_BUFFER,
                Watch::Contents => FOLDER_BUFFER,
            }
        ]
        .into_boxed_slice(),
        overlapped: Box::default(),
        reading: false,
        renamed_from: None,
        filter: match what {
            Watch::Names => FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
            Watch::Contents => {
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
            }
        },
    };
    reader.start()?;
    let released = Arc::new(AtomicBool::new(false));
    let (closed, wait_closed) = mpsc::channel();
    let ejectable = {
        let (stop, released) = (stop.clone(), released.clone());
        volumes::before_ejection(reader.dir.0, move || {
            released.store(true, Ordering::SeqCst);
            // SAFETY: `stop` est ouvert tant que cette fonction existe.
            let _ = unsafe { SetEvent(stop.0) };
            let _ = wait_closed.recv_timeout(Duration::from_secs(3));
        })
        .ok()
    };
    let stop_too = stop.clone();
    let thread = std::thread::Builder::new()
        .name("volt-watch".into())
        .spawn(move || {
            loop {
                match reader.next(&stop_too) {
                    Some(Event::Lost) => return on_event(Event::Lost),
                    Some(event) => on_event(event),
                    None => {
                        // Ferme le dossier : l'éjection n'attend que cela.
                        drop(reader);
                        let _ = closed.send(());
                        if released.load(Ordering::SeqCst) {
                            on_event(Event::Released);
                        }
                        return;
                    }
                }
                if reader.start().is_err() {
                    return on_event(Event::Lost);
                }
            }
        })
        .map_err(Error::from)?;
    Ok(Watcher {
        _ejectable: ejectable,
        stop,
        thread: Some(thread),
    })
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: `stop` est ouvert tant que cette valeur existe.
        let signalled = unsafe { SetEvent(self.stop.0) };
        if let (Ok(()), Some(thread)) = (signalled, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

struct Reader {
    dir: Handle,
    done: Handle,
    root: PathBuf,
    /// Des `u32`, pour l'alignement exigé par ReadDirectoryChangesW.
    buffer: Box<[u32]>,
    /// Adresse fixe : le noyau y écrit pendant l'opération.
    overlapped: Box<OVERLAPPED>,
    /// Vrai entre le lancement d'une lecture et sa fin.
    reading: bool,
    /// Ancien nom, en attente du nouveau. Les deux peuvent arriver séparément.
    renamed_from: Option<PathBuf>,
    filter: FILE_NOTIFY_CHANGE,
}

// SAFETY: les pointeurs contenus dans OVERLAPPED ne servent qu'au noyau ; la
// structure est déplacée vers un seul fil et n'est jamais partagée.
unsafe impl Send for Reader {}

impl Reader {
    fn start(&mut self) -> Result<()> {
        *self.overlapped = OVERLAPPED {
            hEvent: self.done.0,
            ..Default::default()
        };
        // SAFETY: tampon et OVERLAPPED sont alloués sur le tas et vivent jusqu'à la
        // fin de l'opération : `next` attend sa fin, ou Drop l'annule et l'attend.
        unsafe {
            ReadDirectoryChangesW(
                self.dir.0,
                self.buffer.as_mut_ptr().cast(),
                size_of_val(&*self.buffer) as u32,
                true,
                self.filter,
                None,
                Some(&mut *self.overlapped),
                None,
            )?;
        }
        self.reading = true;
        Ok(())
    }

    /// Attend la fin de l'opération en cours. `None` si l'arrêt est demandé.
    fn next(&mut self, stop: &Handle) -> Option<Event> {
        let mut len = 0;
        // SAFETY: les identifiants sont ouverts et l'OVERLAPPED est celui de
        // l'opération lancée par `start`.
        let result = unsafe {
            let which = WaitForMultipleObjects(&[stop.0, self.done.0], false, INFINITE);
            if which == WAIT_OBJECT_0 {
                return None;
            }
            GetOverlappedResult(self.dir.0, &*self.overlapped, &mut len, true)
        };
        self.reading = false;
        match result {
            Ok(()) if len > 0 => Some(Event::Changes(self.changes(len as usize))),
            Ok(()) => Some(self.overflow()),
            Err(e) if e.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => Some(self.overflow()),
            Err(_) => Some(Event::Lost),
        }
    }

    fn overflow(&mut self) -> Event {
        self.renamed_from = None;
        Event::Overflow
    }

    fn changes(&mut self, len: usize) -> Vec<Change> {
        let mut out = Vec::new();
        for (action, name) in Records::new(&self.buffer, len) {
            let path = self.root.join(OsString::from_wide(&name));
            match action {
                FILE_ACTION_ADDED => out.push(Change::Added(path)),
                FILE_ACTION_MODIFIED => out.push(Change::Modified(path)),
                FILE_ACTION_REMOVED => out.push(Change::Removed(path)),
                FILE_ACTION_RENAMED_OLD_NAME => self.renamed_from = Some(path),
                FILE_ACTION_RENAMED_NEW_NAME => out.push(match self.renamed_from.take() {
                    Some(from) => Change::Renamed(from, path),
                    None => Change::Added(path),
                }),
                _ => {}
            }
        }
        out
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if self.reading {
            let mut len = 0;
            // SAFETY: l'opération désignée est en cours. Sa fin réelle est attendue :
            // le noyau n'écrit plus dans le tampon quand celui-ci est libéré.
            unsafe {
                let _ = CancelIoEx(self.dir.0, Some(&*self.overlapped));
                let _ = GetOverlappedResult(self.dir.0, &*self.overlapped, &mut len, true);
            }
        }
    }
}

/// Lecture sûre des FILE_NOTIFY_INFORMATION : décalage suivant, action, longueur
/// du nom en octets, puis nom en UTF-16.
struct Records<'a> {
    words: &'a [u32],
    at: Option<usize>,
}

impl<'a> Records<'a> {
    fn new(buffer: &'a [u32], len: usize) -> Self {
        Self {
            words: &buffer[..len.div_ceil(4).min(buffer.len())],
            at: Some(0),
        }
    }
}

impl Iterator for Records<'_> {
    type Item = (FILE_ACTION, Vec<u16>);

    fn next(&mut self) -> Option<Self::Item> {
        let record = self.words.get(self.at.take()?..)?;
        let [next, action, bytes, name @ ..] = record else {
            return None;
        };
        let units = *bytes as usize / 2;
        let name: Vec<u16> = name
            .iter()
            .flat_map(|w| [*w as u16, (*w >> 16) as u16])
            .take(units)
            .collect();
        if name.len() != units {
            return None;
        }
        if *next > 0 {
            let here = self.words.len() - record.len();
            self.at = Some(here + *next as usize / 4);
        }
        Some((FILE_ACTION(*action), name))
    }
}
