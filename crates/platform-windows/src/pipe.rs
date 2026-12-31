//! Canal nommé entre Volt et son service, avec délai sur chaque opération et sur
//! toute la connexion.

use crate::handle::Handle;
use crate::{Error, Result, wide};
use std::io;
use std::marker::PhantomData;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, RevertToSelf, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_CONTEXT_TRACKING,
    SECURITY_IMPERSONATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    ImpersonateNamedPipeClient, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::PCWSTR;

/// Le service abandonne après ce délai un client muet ou qui ne lit pas.
const SERVER_TIMEOUT: Duration = Duration::from_secs(10);
/// Le client laisse au service le temps de lire un grand disque.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(120);
/// Lecture et écriture, sans FILE_CREATE_PIPE_INSTANCE : seul le service crée des
/// instances de son canal.
const CLIENT_ACCESS: u32 = 0x0012_019B;
/// Clients simultanés. Au-delà, ils attendent ou parcourent le disque eux-mêmes.
pub const MAX_CLIENTS: u32 = 4;

/// SYSTEM, administrateurs et identité propre du service : tout. Utilisateurs
/// ouverts localement : `CLIENT_ACCESS`. Accès par le réseau : refusé.
const SDDL: &str = concat!(
    "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012019B;;;IU)",
    // SHA-1 de « VOLTNAMES » : identité attribuée par Windows au service, exigée
    // parce que son jeton est restreint en écriture.
    "(A;;GA;;;S-1-5-80-2281801969-1429853157-2995068619-661216684-1796000701)"
);

pub struct Pipe {
    handle: Handle,
    event: Handle,
    timeout: Duration,
    /// Fin de la connexion, quelle que soit l'activité.
    deadline: Option<Instant>,
}

fn path(name: &str) -> Result<Vec<u16>> {
    wide(&format!(r"\\.\pipe\{name}"))
}

impl Pipe {
    fn new(handle: Handle, timeout: Duration) -> Result<Self> {
        // SAFETY: événement anonyme à réarmement manuel, sans pointeur.
        let event = Handle(unsafe { CreateEventW(None, true, false, None)? });
        Ok(Self {
            handle,
            event,
            timeout,
            deadline: None,
        })
    }

    /// Borne la durée totale : un client qui lit au compte-gouttes ne garde pas la
    /// connexion indéfiniment.
    pub fn finish_within(&mut self, limit: Duration) {
        self.deadline = Some(Instant::now() + limit);
    }

    /// Crée une instance côté service. `first` exige d'être le tout premier : un
    /// programme qui aurait réservé ce nom avant le service est ainsi détecté.
    pub fn listen(name: &str, first: bool) -> Result<Self> {
        let (name, sddl) = (path(name)?, wide(SDDL)?);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            FILE_FLAGS_AND_ATTRIBUTES(0)
        };
        // SAFETY: chaînes terminées par un zéro ; le descripteur vit pendant la
        // création du canal, puis est libéré une seule fois.
        let handle = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let security = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                MAX_CLIENTS,
                64 << 10,
                4 << 10,
                0,
                Some(&security),
            );
            let error = Error::from_thread();
            LocalFree(Some(HLOCAL(descriptor.0)));
            if handle.is_invalid() {
                return Err(error);
            }
            Handle(handle)
        };
        Self::new(handle, SERVER_TIMEOUT)
    }

    /// Attend un client, sans limite de durée.
    pub fn accept(&mut self) -> io::Result<()> {
        let done = self.overlapped(None, |handle, overlapped| {
            // SAFETY: voir `overlapped`, qui garde la structure en vie jusqu'à la fin.
            unsafe { ConnectNamedPipe(handle.0, Some(overlapped)) }
        });
        match done {
            // Le client s'est connecté entre la création et l'attente.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32) => Ok(()),
            other => other.map(|_| ()),
        }
    }

    /// Rend cette instance disponible pour le client suivant, après avoir laissé à celui-ci
    /// le temps de tout lire. La garder ouverte empêche un autre programme de prendre ce
    /// nom entre deux clients.
    pub fn next_client(&mut self) {
        self.finish_within(self.timeout);
        // Fin du flux quand le client ferme sa connexion.
        // L'échéance est revue ici aussi : une lecture déjà prête aboutit même en retard.
        while self.deadline.is_some_and(|d| Instant::now() < d)
            && matches!(io::Read::read(self, &mut [0; 64]), Ok(1..))
        {}
        self.deadline = None;
        // SAFETY: le canal est ouvert, sans opération en cours. Un échec signifie que le
        // client est déjà détaché.
        let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
    }

    /// Se connecte au canal, mais n'y écrit rien tant que `server_is` n'a pas
    /// reconnu le processus serveur. Avant la première écriture, un faux serveur ne
    /// peut pas prendre l'identité du client, grâce au suivi dynamique : sans lui,
    /// cette identité serait transmise dès l'ouverture.
    pub fn connect(name: &str, server_is: impl Fn(u32) -> bool) -> Result<Self> {
        let name = path(name)?;
        let mut pid = 0;
        // SAFETY: `name` se termine par un zéro ; `pid` est valide pendant l'appel.
        let handle = unsafe {
            let handle = Handle(CreateFileW(
                PCWSTR(name.as_ptr()),
                CLIENT_ACCESS,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED
                    | SECURITY_SQOS_PRESENT
                    | SECURITY_IMPERSONATION
                    | SECURITY_CONTEXT_TRACKING,
                None,
            )?);
            GetNamedPipeServerProcessId(handle.0, &mut pid)?;
            handle
        };
        if !server_is(pid) {
            return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
        }
        Self::new(handle, CLIENT_TIMEOUT)
    }

    /// Prend l'identité du client sur ce fil jusqu'à la destruction du résultat.
    /// Il faut avoir déjà lu un message.
    pub fn impersonate(&self) -> Result<Impersonation> {
        // SAFETY: le canal est ouvert ; RevertToSelf est assuré par Drop.
        unsafe { ImpersonateNamedPipeClient(self.handle.0)? };
        Ok(Impersonation(PhantomData))
    }

    /// Lance une opération et attend sa fin, ou l'annule après `limit`.
    fn overlapped(
        &mut self,
        limit: Option<Duration>,
        start: impl FnOnce(&Handle, *mut OVERLAPPED) -> Result<()>,
    ) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.event.0,
            ..Default::default()
        };
        if let Err(e) = start(&self.handle, &mut overlapped)
            && e.code() != ERROR_IO_PENDING.to_hresult()
        {
            return Err(system_error(&e));
        }
        let mut done = 0;
        let left = self
            .deadline
            .map(|d| d.saturating_duration_since(Instant::now()));
        let limit = limit.into_iter().chain(left).min();
        let limit = limit.map_or(INFINITE, |d| d.as_millis() as u32);
        // SAFETY: `overlapped` et le tampon de l'appelant restent en vie ici : dans
        // tous les cas la fin réelle de l'opération est attendue avant de sortir.
        let result = unsafe {
            if WaitForSingleObject(self.event.0, limit) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.handle.0, Some(&overlapped));
            }
            GetOverlappedResult(self.handle.0, &overlapped, &mut done, true)
        };
        result.map(|()| done as usize).map_err(|e| system_error(&e))
    }
}

/// Code Win32 d'origine, pour que `raw_os_error` soit utilisable.
fn system_error(e: &Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

impl io::Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let done = self.overlapped(Some(self.timeout), |handle, overlapped| {
            // SAFETY: `buf` et `overlapped` vivent jusqu'à la fin de l'opération.
            unsafe { ReadFile(handle.0, Some(buf), None, Some(overlapped)) }
        });
        match done {
            // L'autre extrémité est fermée : fin normale du flux.
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE.0 as i32) => Ok(0),
            other => other,
        }
    }
}

impl io::Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.overlapped(Some(self.timeout), |handle, overlapped| {
            // SAFETY: `buf` et `overlapped` vivent jusqu'à la fin de l'opération.
            unsafe { WriteFile(handle.0, Some(buf), None, Some(overlapped)) }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Lié au fil courant : ni Send, ni Sync.
pub struct Impersonation(PhantomData<*const ()>);

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: appel sans argument, sur le fil qui a pris l'identité.
        if unsafe { RevertToSelf() }.is_err() {
            // Continuer avec une identité inattendue serait dangereux.
            std::process::abort();
        }
    }
}
