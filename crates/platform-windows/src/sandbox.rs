//! Exécute `volt-extract` sans aucun droit, sur un seul document.
//!
//! Le processus tourne dans un AppContainer sans capacité : ni réseau, ni accès
//! aux fichiers de l'utilisateur. Windows lui réserve un dossier, qui reste vide. Un
//! job limite sa mémoire et son temps de calcul, lui interdit de créer un autre
//! processus, et le tue avec Volt.

use crate::handle::Handle;
use crate::{Error, Result, acl, wide};
use std::fs::File;
use std::io::ErrorKind;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::Duration;
use volt_core::extraction::{Kind, read_response, write_request};
use volt_core::sense::{Hello, read_hello, read_vectors, write_texts};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, HANDLE, HANDLE_FLAG_INHERIT, NTSTATUS, STATUS_ACCESS_DENIED,
    STATUS_DLL_INIT_FAILED, STATUS_DLL_NOT_FOUND, STATUS_ENTRYPOINT_NOT_FOUND,
    SetHandleInformation,
};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows::Win32::Security::{FreeSid, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_JOB_MEMORY,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PRIORITY_CLASS,
    JOB_OBJECT_LIMIT_PROCESS_TIME, JOB_OBJECT_UILIMIT, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, IDLE_PRIORITY_CLASS,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, NORMAL_PRIORITY_CLASS,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

const CONTAINER: &str = "Volt.Extract";

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Temps de calcul accordé au document.
    pub cpu: Duration,
    /// Délai réel, plus long : sur une machine chargée, le processus attend son tour.
    pub time: Duration,
    pub memory: usize,
    /// Vrai si l'utilisateur n'attend pas : tout le reste passe avant.
    pub background: bool,
}

/// Le texte n'a pas pu être lu, sans que le document soit forcément en cause.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Le processus n'a pas pu démarrer.
    Sandbox(Error),
    /// Délai réel dépassé.
    TimedOut,
    /// Windows n'a aucune langue de reconnaissance : aucune image ne peut être lue.
    NoOcr,
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self::Sandbox(e)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            cpu: Duration::from_secs(20),
            time: Duration::from_secs(120),
            memory: 512 << 20,
            background: true,
        }
    }
}

struct Container(PSID);

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: SID alloué par Windows pour l'appelant, libéré une seule fois.
        unsafe { FreeSid(self.0) };
    }
}

fn container() -> Result<Container> {
    // Deux créations simultanées du même profil échouent sous Windows.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let name = wide(CONTAINER)?;
    let name = PCWSTR(name.as_ptr());
    // SAFETY: `name` se termine par un zéro et vit pendant les deux appels.
    unsafe {
        match CreateAppContainerProfile(name, name, name, None) {
            Err(e) if e.code() == ERROR_ALREADY_EXISTS.to_hresult() => {
                DeriveAppContainerSidFromAppContainerName(name).map(Container)
            }
            other => other.map(Container),
        }
    }
}

/// Retire de Windows l'identité du bac à sable, à la désinstallation. Sans effet si
/// elle n'existe pas.
pub fn remove_profile() -> Result<()> {
    let name = wide(CONTAINER)?;
    // SAFETY: `name` se termine par un zéro et vit pendant l'appel.
    unsafe { DeleteAppContainerProfile(PCWSTR(name.as_ptr())) }
}

pub struct Extractor {
    exe: PathBuf,
    limits: Limits,
    container: Container,
}

// SAFETY: le SID est une zone mémoire jamais modifiée après sa création, lisible
// depuis tout fil et libérée une seule fois.
unsafe impl Send for Extractor {}

impl Extractor {
    /// Échoue si le bac à sable n'est pas disponible : aucun document n'est alors
    /// lu, plutôt que de le lire sans protection.
    pub fn new(exe: &Path, limits: Limits) -> Result<Self> {
        let container = container()?;
        acl::allow_execute(exe, &acl::sid_text(container.0)?)?;
        Ok(Self {
            exe: exe.to_owned(),
            limits,
            container,
        })
    }

    /// Texte du document. `None` s'il est illisible, s'il demande trop de calcul ou de
    /// mémoire, ou s'il a fait échouer le processus.
    pub fn extract(
        &self,
        kind: Kind,
        document: &[u8],
    ) -> std::result::Result<Option<String>, Failure> {
        let job = self.job()?;
        let (child_in, mut parent_in) = pipe::<Handle, File>(true)?;
        let (parent_out, child_out) = pipe::<File, Handle>(false)?;
        let process = self.spawn(&job, child_in, child_out)?;

        std::thread::scope(|s| {
            // Écrire et lire en même temps : un processus qui ne lit pas tout, ou
            // qui répond trop tôt, ne peut pas bloquer Volt.
            s.spawn(move || {
                // Le tube se ferme à la fin de ce fil.
                let _ = write_request(&mut parent_in, kind, document);
            });
            let (tx, rx) = mpsc::channel();
            s.spawn(move || {
                let _ = tx.send(read_response(parent_out));
            });
            let answer = rx.recv_timeout(self.limits.time);
            let failure = match &answer {
                Ok(Err(_)) => start_failure(&process),
                _ => None,
            };
            // Tuer le job ferme les tubes, ce qui termine les deux fils.
            // SAFETY: `job` est ouvert.
            let _ = unsafe { TerminateJobObject(job.0, 1) };
            match (failure, answer) {
                (Some(e), _) => Err(e.into()),
                (None, Err(_)) => Err(Failure::TimedOut),
                (None, Ok(Ok(text))) => Ok(text),
                (None, Ok(Err(e))) if e.kind() == ErrorKind::Unsupported => Err(Failure::NoOcr),
                (None, _) => Ok(None),
            }
        })
    }

    fn priority(&self) -> PROCESS_CREATION_FLAGS {
        if self.limits.background {
            IDLE_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        }
    }

    fn job(&self) -> Result<Handle> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_TIME
            | JOB_OBJECT_LIMIT_PRIORITY_CLASS;
        // En unités de 100 ns.
        limits.BasicLimitInformation.PerProcessUserTimeLimit =
            i64::try_from(self.limits.cpu.as_nanos() / 100).unwrap_or(i64::MAX);
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.BasicLimitInformation.PriorityClass = self.priority().0;
        limits.JobMemoryLimit = self.limits.memory;
        // Toutes les restrictions d'interface : presse-papiers, bureau, raccourcis…
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT(0xFF),
        };
        // SAFETY: chaque structure est transmise avec sa propre taille et la classe
        // d'information correspondante.
        unsafe {
            let job = Handle(CreateJobObjectW(None, None)?);
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            SetInformationJobObject(
                job.0,
                JobObjectBasicUIRestrictions,
                (&raw const ui).cast(),
                size_of_val(&ui) as u32,
            )?;
            Ok(job)
        }
    }

    /// Les extrémités du tube données au processus sont fermées ici après son
    /// lancement : sa mort devient visible comme une fin de fichier.
    fn spawn(&self, job: &Handle, input: Handle, output: Handle) -> Result<Handle> {
        let exe = crate::wide_units(self.exe.as_os_str().encode_wide().collect())?;
        let jobs = [job.0];
        let inherited = [input.0, output.0];
        let capabilities = SECURITY_CAPABILITIES {
            AppContainerSid: self.container.0,
            ..Default::default()
        };
        let mut attributes = Attributes::new(3)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherited)?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: input.0,
                hStdOutput: output.0,
                ..Default::default()
            },
            lpAttributeList: attributes.list(),
        };
        // Rien sur l'utilisateur n'est transmis. Pour un AppContainer, Windows exige
        // LOCALAPPDATA, dont il tire aussi TEMP : cette valeur ne révèle rien, et le
        // processus n'a accès qu'au dossier vide que Windows réserve à ce conteneur.
        // Son moteur OCR cherche ses langues d'après le dossier de Windows.
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let environment: Vec<u16> =
            format!("LOCALAPPDATA={root}\0SystemRoot={root}\0windir={root}\0\0")
                .encode_utf16()
                .collect();
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: `exe` se termine par un zéro et est passé comme programme, sans
        // ligne de commande. Les attributs, et tout ce qu'ils désignent, vivent
        // jusqu'à la fin de l'appel. Seuls les deux tubes sont hérités.
        unsafe {
            CreateProcessW(
                PCWSTR(exe.as_ptr()),
                Some(PWSTR::null()),
                None,
                None,
                true,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | self.priority(),
                Some(environment.as_ptr().cast()),
                None,
                (&raw const startup).cast(),
                &mut info,
            )?;
        }
        drop(Handle(info.hThread));
        Ok(Handle(info.hProcess))
    }
}

type Vectors = Vec<Vec<f32>>;

/// Processus isolé qui reste ouvert pour changer des textes en vecteurs. Il a les mêmes
/// limites que l'extracteur, avec plus de mémoire et sans limite de calcul.
pub struct Helper {
    job: Handle,
    hello: Hello,
    questions: mpsc::Sender<Vec<String>>,
    answers: mpsc::Receiver<std::io::Result<Vectors>>,
}

impl Helper {
    /// Charger le modèle prend une à deux secondes, plus sur un disque lent.
    const LOAD: Duration = Duration::from_secs(120);
    const ANSWER: Duration = Duration::from_secs(300);

    /// `files` sont les seuls fichiers que le processus pourra lire.
    pub fn start(
        exe: &Path,
        files: &[PathBuf],
        background: bool,
    ) -> std::result::Result<Self, Failure> {
        let limits = Limits {
            cpu: Duration::MAX,
            time: Self::ANSWER,
            memory: 1 << 30,
            background,
        };
        let sandbox = Extractor::new(exe, limits)?;
        let container = acl::sid_text(sandbox.container.0)?;
        for file in files {
            acl::allow_execute(file, &container)?;
        }
        let job = sandbox.job()?;
        let (child_in, mut input) = pipe::<Handle, File>(true)?;
        let (mut output, child_out) = pipe::<File, Handle>(false)?;
        let process = sandbox.spawn(&job, child_in, child_out)?;
        let (hello_tx, hello_rx) = mpsc::channel();
        let (questions, asked) = mpsc::channel::<Vec<String>>();
        let (tx, answers) = mpsc::channel();
        // Seul ce fil parle au processus, qui pourrait ne plus lire ou ne plus répondre. Il
        // ne lit qu'une réponse par question : rien ne s'accumule. Il s'arrête quand le tube
        // se ferme, donc au plus tard avec le processus.
        let talk = move || {
            let hello = read_hello(&mut output);
            let dimension = hello.as_ref().map_or(0, |h| h.dimension);
            if hello_tx.send(hello).is_err() || dimension == 0 {
                return;
            }
            for texts in asked {
                let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
                let answer = write_texts(&mut input, &texts)
                    .and_then(|()| read_vectors(&mut output, dimension));
                let ended = answer.is_err();
                if tx.send(answer).is_err() || ended {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("volt-sense".into());
        let started = thread.spawn(talk).map_err(Error::from);
        let hello = started.map(|_| hello_rx.recv_timeout(Self::LOAD));
        match hello {
            Ok(Ok(Ok(hello))) => Ok(Self {
                job,
                hello,
                questions,
                answers,
            }),
            other => {
                // SAFETY: `job` est ouvert.
                let _ = unsafe { TerminateJobObject(job.0, 1) };
                if let Err(e) = other {
                    return Err(e.into());
                }
                Err(start_failure(&process).map_or(Failure::TimedOut, Failure::Sandbox))
            }
        }
    }

    pub fn hello(&self) -> Hello {
        self.hello
    }

    /// Un vecteur par texte. Après une erreur, le processus est arrêté : il en faut un autre.
    pub fn embed(&mut self, texts: &[&str]) -> std::io::Result<Vectors> {
        let question = texts.iter().map(|t| (*t).to_owned()).collect();
        let sent = self.questions.send(question);
        let answer = match sent {
            Ok(()) => self.answers.recv_timeout(Self::ANSWER),
            Err(_) => return Err(ErrorKind::BrokenPipe.into()),
        };
        let found = answer
            .unwrap_or_else(|_| Err(ErrorKind::TimedOut.into()))
            .and_then(|found| {
                (found.len() == texts.len())
                    .then_some(found)
                    .ok_or_else(|| ErrorKind::InvalidData.into())
            });
        if found.is_err() {
            self.stop();
        }
        found
    }

    fn stop(&self) {
        // SAFETY: `job` est ouvert.
        let _ = unsafe { TerminateJobObject(self.job.0, 1) };
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Erreur de Windows si ce processus s'est terminé avant même d'exécuter son code.
fn start_failure(process: &Handle) -> Option<Error> {
    let mut code = 0;
    // SAFETY: `process` est ouvert et `code` valide pendant l'appel. L'attente laisse
    // à un processus qui vient de fermer ses tubes le temps de se terminer.
    unsafe {
        WaitForSingleObject(process.0, 2_000);
        GetExitCodeProcess(process.0, &mut code).ok()?;
    }
    let status = NTSTATUS(code as i32);
    [
        STATUS_ACCESS_DENIED,
        STATUS_DLL_NOT_FOUND,
        STATUS_DLL_INIT_FAILED,
        STATUS_ENTRYPOINT_NOT_FOUND,
    ]
    .contains(&status)
    .then(|| status.into())
}

/// Tube anonyme (lecture, écriture). Seule l'extrémité du processus enfant est
/// transmissible : celle de lecture si `child_reads`, sinon celle d'écriture.
fn pipe<R: From<Handle>, W: From<Handle>>(child_reads: bool) -> Result<(R, W)> {
    let inherit = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..Default::default()
    };
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: `read` et `write` reçoivent deux identifiants dont `Handle` devient
    // aussitôt propriétaire.
    unsafe {
        CreatePipe(&mut read, &mut write, Some(&inherit), 0)?;
        let (read, write) = (Handle(read), Handle(write));
        let parent = if child_reads { &write } else { &read };
        SetHandleInformation(parent.0, HANDLE_FLAG_INHERIT.0, Default::default())?;
        Ok((read.into(), write.into()))
    }
}

impl From<Handle> for File {
    fn from(handle: Handle) -> Self {
        let raw = std::mem::ManuallyDrop::new(handle).0;
        // SAFETY: `File` devient seul propriétaire, `Handle` n'étant plus détruit.
        unsafe { File::from_raw_handle(raw.0) }
    }
}

/// Liste d'attributs de lancement, dans un bloc de la taille voulue par Windows.
struct Attributes<'a> {
    memory: Vec<u64>,
    borrowed: std::marker::PhantomData<&'a ()>,
}

impl<'a> Attributes<'a> {
    fn new(count: u32) -> Result<Self> {
        let mut size = 0;
        // SAFETY: ce premier appel ne fait que renseigner la taille, et échoue
        // toujours ; le second reçoit un bloc de cette taille.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &mut size);
            let mut a = Self {
                memory: vec![0; size.div_ceil(8)],
                borrowed: std::marker::PhantomData,
            };
            InitializeProcThreadAttributeList(Some(a.list()), count, None, &mut size)?;
            Ok(a)
        }
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.memory.as_mut_ptr().cast())
    }

    /// Windows garde l'adresse de `value` : l'emprunt dure autant que la liste.
    fn set<T: ?Sized>(&mut self, attribute: u32, value: &'a T) -> Result<()> {
        // SAFETY: la liste est initialisée, et `value` vit plus longtemps qu'elle.
        unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute as usize,
                Some((&raw const *value).cast()),
                size_of_val(value),
                None,
                None,
            )
        }
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: liste initialisée par `new`, détruite une seule fois.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}
