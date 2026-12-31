//! Fichiers de Volt : réglages et usage. Jamais appelé depuis le fil d'interface.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use volt_core::config::Config;
use volt_core::usage::Usage;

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

    pub fn service(&self) -> PathBuf {
        self.program.join("volt-service.exe")
    }

    pub fn save_config(&self, config: &Config) -> io::Result<()> {
        let text = config.to_toml().map_err(io::Error::other)?;
        self.replace("settings.toml", text.as_bytes())
    }

    /// Un fichier illisible est conservé sous `settings.invalid.toml`.
    pub fn config(&self) -> Config {
        let path = self.dir.join("settings.toml");
        let Ok(text) = fs::read_to_string(&path) else {
            return Config::default();
        };
        Config::from_toml(&text).unwrap_or_else(|_| {
            let _ = fs::rename(&path, self.dir.join("settings.invalid.toml"));
            Config::default()
        })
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

    /// Écrit à côté puis remplace : une coupure ne laisse jamais un fichier tronqué.
    fn replace(&self, name: &str, content: &[u8]) -> io::Result<()> {
        let temp = self.dir.join(format!("{name}.tmp"));
        let mut file = fs::File::create(&temp)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, self.dir.join(name))
    }
}
