//! Fichiers de Volt : réglages et usage. Jamais appelé depuis le fil d'interface.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use volt_core::config::Config;
use volt_core::history::History;
use volt_core::lang::Lang;
use volt_core::usage::Usage;
use volt_platform_windows::{protect, system};

const HISTORY: &str = "clipboard.bin";

#[derive(Clone)]
pub struct Storage {
    dir: PathBuf,
    /// Dossier de l'exécutable, où se trouvent aussi `volt-extract.exe` et
    /// `volt-service.exe`.
    program: PathBuf,
    /// Faux si `dir` est lisible par d'autres (clé USB en FAT, sans droits d'accès).
    private: bool,
}

impl Storage {
    /// À côté de l'exécutable si `portable.txt` s'y trouve, sinon dans le profil
    /// local de l'utilisateur.
    pub fn open() -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let beside = exe.parent().unwrap_or(Path::new(".")).to_owned();
        let dir = if beside.join("portable.txt").is_file() {
            beside.join("data")
        } else {
            let local = std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| io::Error::other("LOCALAPPDATA absent"))?;
            PathBuf::from(local).join("Volt")
        };
        fs::create_dir_all(&dir)?;
        let private = volt_platform_windows::acl::make_private(&dir).is_ok();
        Ok(Self {
            dir,
            program: beside,
            private,
        })
    }

    pub fn data(&self) -> &Path {
        &self.dir
    }

    /// `None` s'il ne peut pas être réservé à l'utilisateur : rien n'est alors écrit.
    pub fn names_index(&self) -> Option<PathBuf> {
        self.private.then(|| self.dir.join("names.idx"))
    }

    /// `None` dans le même cas.
    pub fn content_index(&self) -> Option<PathBuf> {
        self.private.then(|| self.dir.join("content"))
    }

    pub fn extractor(&self) -> PathBuf {
        self.program.join("volt-extract.exe")
    }

    /// Module de la recherche par le sens, installé à part.
    pub fn sense(&self) -> PathBuf {
        self.program.join("sense").join("volt-sense.exe")
    }

    pub fn vectors(&self) -> Option<PathBuf> {
        self.private.then(|| self.dir.join("sense.vec"))
    }

    pub fn service(&self) -> PathBuf {
        self.program.join("volt-service.exe")
    }

    pub fn save_config(&self, config: &Config) -> io::Result<()> {
        let text = config.to_toml().map_err(io::Error::other)?;
        self.replace("settings.toml", text.as_bytes())
    }

    /// Le booléen dit si des réglages illisibles ont été écartés. Leur fichier est alors
    /// gardé sous `settings.invalid.toml`.
    pub fn config(&self) -> (Config, bool) {
        let (mut config, dropped) = self.read_config();
        // L'historique n'existe que si l'utilisateur l'a activé. Des réglages abîmés ne
        // doivent ni l'arrêter, ni le faire effacer au prochain enregistrement.
        if self.dir.join(HISTORY).exists() && !self.refuses_history() {
            config.clipboard_history = true;
        }
        (config, dropped)
    }

    fn read_config(&self) -> (Config, bool) {
        let path = self.dir.join("settings.toml");
        let Ok(bytes) = fs::read(&path) else {
            return (Config::first(Lang::from_locale(&system::locale())), false);
        };
        let read = String::from_utf8(bytes)
            .ok()
            .and_then(|text| Config::from_toml(&text).ok())
            .unwrap_or_else(|| (Config::default(), true));
        if read.1 {
            let _ = fs::copy(&path, self.dir.join("settings.invalid.toml"));
        }
        read
    }

    pub fn usage(&self) -> Usage {
        fs::read_to_string(self.dir.join("usage.toml"))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save_usage(&self, usage: &Usage) -> io::Result<()> {
        let text = toml::to_string(usage).map_err(io::Error::other)?;
        self.replace("usage.toml", text.as_bytes())
    }

    /// Historique du presse-papiers, vide s'il n'existe pas ou vient d'un autre compte.
    /// Échoue si le fichier ne peut pas être lu pour l'instant : le remplacer par un
    /// historique vide l'effacerait.
    pub fn history(&self) -> io::Result<History> {
        let bytes = match fs::read(self.dir.join(HISTORY)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(History::default()),
            other => other?,
        };
        let plain = protect::unprotect(&bytes).ok();
        Ok(plain
            .and_then(|bytes| History::from_bytes(&bytes))
            .unwrap_or_default())
    }

    /// Chiffré pour ce compte. Sur un disque sans droits d'accès, rien n'est écrit :
    /// l'historique ne dure que le temps de l'exécution.
    pub fn save_history(&self, history: &History) -> io::Result<()> {
        if !self.private {
            return Ok(());
        }
        let bytes = history.to_bytes().map_err(io::Error::other)?;
        self.replace(HISTORY, &protect::protect(&bytes)?)
    }

    /// Une écriture interrompue a pu laisser une copie à côté.
    pub fn delete_history(&self) -> io::Result<()> {
        let remove = |path| match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        let copy = remove(self.temporary(HISTORY));
        remove(self.dir.join(HISTORY)).and(copy)
    }

    /// Vrai si le fichier de réglages dit clairement de ne pas garder d'historique. Un
    /// fichier absent ou abîmé ne dit rien.
    pub fn refuses_history(&self) -> bool {
        fs::read_to_string(self.dir.join("settings.toml"))
            .ok()
            .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
            .is_some_and(|t| t.get("clipboard_history") == Some(&false.into()))
    }

    fn temporary(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.tmp"))
    }

    /// Écrit à côté puis remplace : une coupure ne laisse jamais un fichier tronqué.
    fn replace(&self, name: &str, content: &[u8]) -> io::Result<()> {
        let temp = self.temporary(name);
        let write = || {
            let mut file = fs::File::create(&temp)?;
            file.write_all(content)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.dir.join(name))
        };
        write().inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
    }
}
