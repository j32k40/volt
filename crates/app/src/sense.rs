//! Recherche par le sens : lance le module `volt-sense` et garde ses vecteurs.
//!
//! Le module est livré à part, dans le dossier `sense` à côté de Volt. Il n'est lancé que
//! pour préparer des documents ou répondre à une recherche, puis il est fermé.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use volt_index_content::{Model, Vectors};
use volt_platform_windows::sandbox::Helper;

pub struct Sense {
    exe: PathBuf,
    /// Absent si le dossier de Volt ne peut pas être protégé.
    file: Option<PathBuf>,
    vectors: Mutex<Option<Arc<Vectors>>>,
}

impl Sense {
    pub fn new(exe: PathBuf, file: Option<PathBuf>) -> Self {
        Self {
            exe,
            file,
            vectors: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Vectors>>> {
        self.vectors.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `background` cède la place à tout le reste.
    pub fn start(&self, background: bool) -> Option<Helper> {
        let folder = self.exe.parent().unwrap_or(Path::new(""));
        let files = ["model.onnx", "tokenizer.json"].map(|name| folder.join(name));
        Helper::start(&self.exe, &files, background).ok()
    }

    /// Vecteurs déjà préparés, sans lancer le module.
    pub fn known(&self) -> Option<Arc<Vectors>> {
        let mut vectors = self.lock();
        if vectors.is_none() {
            let file = self.file.as_ref()?;
            *vectors = Vectors::reopen(file).ok().flatten().map(Arc::new);
        }
        vectors.clone()
    }

    /// Vecteurs du modèle de ce module. Ceux d'un autre modèle sont effacés.
    pub fn vectors(&self, helper: &Helper) -> Option<Arc<Vectors>> {
        let hello = helper.hello();
        let model = Model {
            hash: hello.model,
            dimension: hello.dimension,
        };
        if let Some(vectors) = self.known().filter(|v| v.model() == model) {
            return Some(vectors);
        }
        let mut vectors = self.lock();
        *vectors = None;
        let opened = Vectors::open(self.file.as_ref()?, model).ok();
        *vectors = opened.map(Arc::new);
        vectors.clone()
    }

    /// Efface tout ce qui a été préparé.
    pub fn forget(&self) -> std::io::Result<()> {
        *self.lock() = None;
        let remove = |path: &Path| match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        let Some(file) = &self.file else {
            return Ok(());
        };
        let copy = remove(&file.with_extension("new"));
        remove(file).and(copy)
    }
}
