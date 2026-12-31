//! Lecture de la MFT et du journal USN. Réservé au service, qui en a le droit.

use crate::handle::Handle;
use crate::{Error, Result, wide_units};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use volt_core::usn::{self, Record};
use volt_core::volume::Position;
use windows::Win32::Foundation::{ERROR_HANDLE_EOF, GENERIC_READ};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR,
    FILE_ID_DESCRIPTOR_0, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdType, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, OPEN_EXISTING, OpenFileById, VOLUME_NAME_DOS,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, MFT_ENUM_DATA_V0,
    READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows::core::PCWSTR;

const BUFFER: usize = 256 << 10;

pub struct Volume {
    /// Accès brut au volume, pour les seules demandes de contrôle ci-dessous.
    raw: Handle,
    root: Handle,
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
        let root = open(Path::new(&format!(r"{letter}:\")), FILE_READ_ATTRIBUTES.0)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: `root` est ouvert et `info` valide pendant l'appel.
        unsafe { GetFileInformationByHandle(root.0, &mut info)? };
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

    /// Tous les fichiers et dossiers du volume, d'après la MFT.
    pub fn list(&self) -> Result<Vec<Record>> {
        // Sans borne : un fichier modifié pendant la lecture serait sinon oublié.
        let mut from = MFT_ENUM_DATA_V0 {
            HighUsn: i64::MAX,
            ..Default::default()
        };
        let mut out = Vec::new();
        self.each(
            FSCTL_ENUM_USN_DATA,
            |next| {
                if let Some(next) = next {
                    from.StartFileReferenceNumber = next;
                }
                (&raw const from).cast::<u8>()
            },
            size_of::<MFT_ENUM_DATA_V0>(),
            &mut out,
        )?;
        Ok(out)
    }

    /// Créations, suppressions et renommages depuis `since`.
    pub fn changes(&self, since: Position) -> Result<(Vec<Record>, i64)> {
        let mut from = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: since.next,
            ReasonMask: usn::REASON_CREATE
                | usn::REASON_DELETE
                | usn::REASON_RENAME_OLD
                | usn::REASON_RENAME_NEW,
            UsnJournalID: since.journal,
            ..Default::default()
        };
        let mut out = Vec::new();
        let next = self.each(
            FSCTL_READ_USN_JOURNAL,
            |next| {
                if let Some(next) = next {
                    from.StartUsn = next as i64;
                }
                (&raw const from).cast::<u8>()
            },
            size_of::<READ_USN_JOURNAL_DATA_V0>(),
            &mut out,
        )?;
        Ok((out, next.map_or(since.next, |n| n as i64)))
    }

    /// Répète une demande dont chaque réponse commence par la position suivante.
    fn each(
        &self,
        code: u32,
        mut input: impl FnMut(Option<u64>) -> *const u8,
        input_len: usize,
        out: &mut Vec<Record>,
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
            let before = out.len();
            out.extend(usn::records(&bytes));
            let stuck = next == Some(*first);
            next = Some(*first);
            if out.len() == before && (rest.is_empty() || stuck) {
                return Ok(next);
            }
        }
    }

    /// Ouvre un dossier par son numéro, avec l'identité du fil courant. Réussit
    /// seulement si celle-ci a le droit d'en lister le contenu.
    pub fn open_listable(&self, id: u64) -> Result<Dir> {
        let descriptor = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: id as i64 },
        };
        // SAFETY: `descriptor` est complet et vit pendant l'appel ; `root` désigne
        // le volume. L'identifiant obtenu est fermé par `Handle`.
        unsafe {
            OpenFileById(
                self.root.0,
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

/// Vrai si l'identité du fil courant peut lister ce dossier.
pub fn is_listable(dir: &Path) -> bool {
    open(dir, FILE_LIST_DIRECTORY.0).is_ok()
}

pub struct Dir(Handle);

impl Dir {
    /// Chemin actuel, comme « \\?\C:\Users ». Ce préfixe lève la limite de 260
    /// caractères.
    pub fn path(&self) -> Result<PathBuf> {
        let mut buffer = vec![0u16; 32_768];
        // SAFETY: le tampon et sa taille sont transmis ensemble.
        let len =
            unsafe { GetFinalPathNameByHandleW(self.0.0, &mut buffer, VOLUME_NAME_DOS) } as usize;
        if len == 0 || len > buffer.len() {
            return Err(Error::from_thread());
        }
        Ok(std::ffi::OsString::from_wide(&buffer[..len]).into())
    }
}
