//! Lecture de la MFT et du journal USN, réservée au service, qui en a le droit, et
//! ouverture de dossiers par leur numéro.

use crate::handle::Handle;
use crate::{Error, Result, wide_units};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use volt_core::usn::{self, Record};
use volt_core::volume::Position;
use windows::Win32::Foundation::{E_UNEXPECTED, ERROR_HANDLE_EOF, GENERIC_READ};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR,
    FILE_ID_DESCRIPTOR_0, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdType, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, OPEN_EXISTING, OpenFileById, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_FILE_USN_DATA, FSCTL_READ_USN_JOURNAL,
    MFT_ENUM_DATA_V0, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows::core::PCWSTR;

const BUFFER: usize = 256 << 10;

/// Racine d'un disque, à partir de laquelle ouvrir ses dossiers par numéro.
pub struct Root {
    handle: Handle,
    drive: char,
}

pub struct Volume {
    /// Accès brut au volume, pour les seules demandes de contrôle ci-dessous.
    raw: Handle,
    root: Root,
    pub root_id: u64,
}

fn open(path: &Path, access: u32) -> Result<Handle> {
    let path = wide_units(path.as_os_str().encode_wide().collect())?;
    // SAFETY: `path` se termine par un zéro ; `Handle` ferme l'identifiant.
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map(Handle)
}

impl Volume {
    /// `drive` est une lettre de A à Z. Échoue si le volume n'est pas en NTFS ou n'a
    /// pas de journal.
    pub fn open(drive: u8) -> Result<(Self, Position)> {
        let letter = char::from(drive);
        let raw = open(Path::new(&format!(r"\\.\{letter}:")), GENERIC_READ.0)?;
        let root = Root::open(drive)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: `root` est ouvert et `info` valide pendant l'appel.
        unsafe { GetFileInformationByHandle(root.handle.0, &mut info)? };
        let root_id = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
        let volume = Self { raw, root, root_id };
        let position = volume.position()?;
        Ok((volume, position))
    }

    fn position(&self) -> Result<Position> {
        let mut data = USN_JOURNAL_DATA_V0::default();
        let mut len = 0;
        // SAFETY: `data` a la taille annoncée.
        unsafe {
            DeviceIoControl(
                self.raw.0,
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some((&raw mut data).cast()),
                size_of_val(&data) as u32,
                Some(&mut len),
                None,
            )?;
        }
        Ok(Position {
            journal: data.UsnJournalID,
            next: data.NextUsn,
        })
    }

    /// Tous les fichiers et dossiers du volume, d'après la MFT. `each` renvoie
    /// `false` pour s'arrêter.
    pub fn list(&self, each: impl FnMut(Record) -> bool) -> Result<()> {
        // Sans borne : un fichier modifié pendant la lecture serait sinon oublié.
        let mut from = MFT_ENUM_DATA_V0 {
            HighUsn: i64::MAX,
            ..Default::default()
        };
        self.each(
            FSCTL_ENUM_USN_DATA,
            |next| {
                if let Some(next) = next {
                    from.StartFileReferenceNumber = next;
                }
                (&raw const from).cast::<u8>()
            },
            size_of::<MFT_ENUM_DATA_V0>(),
            each,
        )?;
        Ok(())
    }

    /// Créations, suppressions et renommages depuis `since`. Renvoie la position
    /// atteinte. `each` renvoie `false` pour s'arrêter.
    pub fn changes(&self, since: Position, each: impl FnMut(Record) -> bool) -> Result<i64> {
        let mut from = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: since.next,
            ReasonMask: usn::REASON_CREATE
                | usn::REASON_DELETE
                | usn::REASON_RENAME_OLD
                | usn::REASON_RENAME_NEW
                | usn::REASON_HARD_LINK,
            UsnJournalID: since.journal,
            ..Default::default()
        };
        let next = self.each(
            FSCTL_READ_USN_JOURNAL,
            |next| {
                if let Some(next) = next {
                    from.StartUsn = next as i64;
                }
                (&raw const from).cast::<u8>()
            },
            size_of::<READ_USN_JOURNAL_DATA_V0>(),
            each,
        )?;
        Ok(next.map_or(since.next, |n| n as i64))
    }

    /// Répète une demande dont chaque réponse commence par la position suivante.
    fn each(
        &self,
        code: u32,
        mut input: impl FnMut(Option<u64>) -> *const u8,
        input_len: usize,
        mut each: impl FnMut(Record) -> bool,
    ) -> Result<Option<u64>> {
        // Des `u64`, pour l'alignement voulu par NTFS.
        let mut buffer = vec![0u64; BUFFER / 8];
        let mut next = None;
        loop {
            let mut len = 0;
            // SAFETY: `input` renvoie l'adresse d'une structure de `input_len` octets
            // qui vit pendant toute la boucle ; `buffer` a la taille annoncée.
            let done = unsafe {
                DeviceIoControl(
                    self.raw.0,
                    code,
                    Some(input(next).cast()),
                    input_len as u32,
                    Some(buffer.as_mut_ptr().cast()),
                    BUFFER as u32,
                    Some(&mut len),
                    None,
                )
            };
            match done {
                Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(next),
                other => other?,
            }
            let words = &buffer[..(len as usize / 8).min(buffer.len())];
            let Some((first, rest)) = words.split_first() else {
                return Ok(next);
            };
            let bytes: Vec<u8> = rest.iter().flat_map(|w| w.to_ne_bytes()).collect();
            let mut any = false;
            for record in usn::records(&bytes) {
                any = true;
                if !each(record) {
                    return Ok(next);
                }
            }
            let stuck = next == Some(*first);
            next = Some(*first);
            if !any && (rest.is_empty() || stuck) {
                return Ok(next);
            }
        }
    }

    /// Vrai si l'identité du fil courant a le droit de lister ce dossier.
    pub fn is_listable(&self, id: u64) -> bool {
        self.root.open_listable(id).is_ok()
    }

    /// Dossier parent d'un dossier, si l'identité du fil courant a le droit de lister
    /// ce dernier.
    pub fn parent_if_listable(&self, id: u64) -> Option<u64> {
        self.root.open_listable(id).ok()?.parent()
    }
}

impl Root {
    pub fn open(drive: u8) -> Result<Self> {
        let drive = char::from(drive);
        let handle = open(Path::new(&format!(r"{drive}:\")), FILE_READ_ATTRIBUTES.0)?;
        Ok(Self { handle, drive })
    }

    /// Chemin actuel d'un dossier que l'utilisateur a le droit de lister.
    pub fn folder(&self, id: u64) -> Result<PathBuf> {
        let path = self.open_listable(id)?.path()?;
        // Un volume monté à deux endroits pourrait répondre par un autre chemin.
        let expected: Vec<u16> = format!(r"\\?\{}:\", self.drive).encode_utf16().collect();
        let path = path.strip_prefix(&expected[..]).ok_or(E_UNEXPECTED)?;
        let mut whole = PathBuf::from(format!(r"{}:\", self.drive));
        whole.push(std::ffi::OsString::from_wide(path));
        Ok(whole)
    }

    /// Ouvre un dossier par son numéro, avec l'identité du fil courant. Réussit
    /// seulement si celle-ci a le droit d'en lister le contenu.
    fn open_listable(&self, id: u64) -> Result<Dir> {
        let descriptor = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id as i64 },
        };
        // SAFETY: `descriptor` est complet et vit pendant l'appel ; `handle` désigne
        // le volume. L'identifiant obtenu est fermé par `Handle`.
        unsafe {
            OpenFileById(
                self.handle.0,
                &descriptor,
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                FILE_FLAG_BACKUP_SEMANTICS,
            )
        }
        .map(|h| Dir(Handle(h)))
    }
}

struct Dir(Handle);

impl Dir {
    fn parent(&self) -> Option<u64> {
        // Des `u64`, pour l'alignement ; assez pour un nom de 255 caractères.
        let mut buffer = [0u64; 128];
        let mut len = 0;
        // SAFETY: le tampon et sa taille sont transmis ensemble ; le dossier est ouvert.
        unsafe {
            DeviceIoControl(
                self.0.0,
                FSCTL_READ_FILE_USN_DATA,
                None,
                0,
                Some(buffer.as_mut_ptr().cast()),
                size_of_val(&buffer) as u32,
                Some(&mut len),
                None,
            )
        }
        .ok()?;
        let bytes: Vec<u8> = buffer.iter().flat_map(|w| w.to_ne_bytes()).collect();
        let record = usn::records(bytes.get(..len as usize)?).next()?;
        Some(record.parent)
    }

    /// Chemin actuel, comme « \\?\C:\Users », en UTF-16.
    fn path(&self) -> Result<Vec<u16>> {
        let mut buffer = vec![0u16; 32_768];
        // SAFETY: le tampon et sa taille sont transmis ensemble.
        let len =
            unsafe { GetFinalPathNameByHandleW(self.0.0, &mut buffer, VOLUME_NAME_DOS) } as usize;
        if len == 0 || len > buffer.len() {
            return Err(Error::from_thread());
        }
        buffer.truncate(len);
        Ok(buffer)
    }
}
