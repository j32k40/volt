//! Ce qui est indexé, et ce qui ne l'est jamais.

use volt_core::extraction::Kind;
use volt_core::text::fold;

/// Au-delà, un fichier texte est presque toujours un journal ou des données.
pub const MAX_TEXT_FILE: u64 = 4 << 20;

/// En dessous, une image est une icône ou un élément de décor.
pub const MIN_IMAGE: u64 = 4 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Text,
    Document(Kind),
}

const TEXT: &[&str] = &[
    "adoc", "asm", "astro", "bas", "bat", "bib", "c", "cc", "clj", "cmake", "cmd", "conf", "cpp",
    "cs", "css", "csv", "cxx", "dart", "diff", "ex", "exs", "f90", "fs", "go", "gradle", "graphql",
    "h", "hpp", "hs", "htm", "html", "ini", "ipynb", "java", "jl", "js", "json", "jsonc", "jsx",
    "kt", "less", "lisp", "log", "lua", "m", "md", "mdx", "ml", "nim", "org", "patch", "php", "pl",
    "proto", "ps1", "psm1", "py", "r", "rb", "rs", "rst", "sass", "scala", "scss", "sh", "slint",
    "sql", "srt", "svelte", "swift", "tex", "text", "toml", "ts", "tsv", "tsx", "txt", "vb", "vue",
    "xml", "yaml", "yml", "zig",
];

/// Extensions de clés, certificats et coffres de mots de passe.
const SECRET_EXTENSIONS: &[&str] = &[
    "1pif",
    "1pux",
    "agilekeychain",
    "asc",
    "gpg",
    "jks",
    "kdb",
    "kdbx",
    "key",
    "keychain",
    "keystore",
    "opvault",
    "ovpn",
    "p12",
    "p8",
    "pem",
    "pfx",
    "pgp",
    "ppk",
    "psafe3",
    "rdp",
    "wallet",
];

const SECRET_NAMES: &[&str] = &[
    ".git-credentials",
    ".htpasswd",
    ".netrc",
    ".npmrc",
    ".pgpass",
    ".pypirc",
    "_netrc",
    "authorized_keys",
    "credentials",
    "credentials.json",
    "credentials.toml",
    "key4.db",
    "known_hosts",
    "local.settings.json",
    "login data",
    "logins.json",
    "secrets.json",
    "secrets.toml",
    "secrets.yaml",
    "secrets.yml",
    "token.json",
    "wallet.dat",
];

/// Dossiers ignorés avec tout leur contenu : secrets, profils de navigateur, et
/// dossiers techniques sans intérêt pour une recherche.
const SKIPPED_FOLDERS: &[&str] = &[
    "$recycle.bin",
    ".aws",
    ".azure",
    ".docker",
    ".git",
    ".gnupg",
    ".hg",
    ".kube",
    ".password-store",
    ".ssh",
    ".svn",
    ".venv",
    "__pycache__",
    "appdata",
    "node_modules",
    "system volume information",
];

const BROWSER_PROFILES: &[&str] = &[
    r"\google\chrome\user data",
    r"\microsoft\edge\user data",
    r"\chromium\user data",
    r"\bravesoftware\brave-browser\user data",
    r"\vivaldi\user data",
    r"\opera software",
    r"\mozilla\firefox",
    r"\thunderbird\profiles",
    r"\librewolf\profiles",
    r"\zen\profiles",
];

fn lower_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_lowercase()
}

/// Vrai pour un dossier à ne pas parcourir du tout.
pub fn skip_folder(path: &str) -> bool {
    let path = path.replace('/', "\\").to_lowercase();
    SKIPPED_FOLDERS.contains(&lower_name(&path).as_str())
        || BROWSER_PROFILES.iter().any(|p| {
            path.find(p)
                .is_some_and(|at| matches!(path.as_bytes().get(at + p.len()), None | Some(b'\\')))
        })
}

/// Vrai pour un fichier dont le nom annonce un secret.
fn is_secret(name: &str) -> bool {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    SECRET_EXTENSIONS.contains(&ext)
        // « .npmrc.txt » : renommé pour être ouvert ou envoyé.
        || is_data(ext) && SECRET_NAMES.contains(&stem)
        || SECRET_NAMES.contains(&name)
        // .env, .env.local, prod.env, mais pas « environnement.txt ».
        || name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        // id_rsa, id_ed25519, id_rsa.bak…
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| name.starts_with(k))
        || is_vault_export(name, ext)
}

/// Documents et données. Le reste est du code, qui peut s'appeler « password.rs ».
fn is_data(ext: &str) -> bool {
    const DATA: &[&str] = &[
        "adoc", "conf", "csv", "htm", "html", "ini", "json", "jsonc", "log", "md", "org", "rst",
        "tex", "text", "toml", "tsv", "txt", "xml", "yaml", "yml",
    ];
    DATA.contains(&ext) || Kind::from_extension(ext).is_some()
}

/// Liste de mots de passe ou de codes, ou export d'un gestionnaire : « Chrome
/// Passwords.csv », « bitwarden_export_20260101.json », « Mots-de-passe.docx »…
fn is_vault_export(name: &str, ext: &str) -> bool {
    /// Sans accents, espaces ni ponctuation.
    const WORDS: &[&str] = &[
        "1password",
        "backupcode",
        "bitwarden",
        "clientsecret",
        "codederecuperation",
        "codesderecuperation",
        "contrasena",
        "dashlane",
        "enpass",
        "keepass",
        "lastpass",
        "motdepasse",
        "motsdepasse",
        "nordpass",
        "password",
        "passwort",
        "phrasederecuperation",
        "protonpass",
        "recoverycode",
        "recoverykey",
        "recoveryphrase",
        "roboform",
        "seedphrase",
    ];
    if !is_data(ext) {
        return false;
    }
    let name = fold(name);
    let mut parts = name.split(|c: char| !c.is_alphanumeric());
    let compact: String = name.chars().filter(|c| c.is_alphanumeric()).collect();
    // « mdp » seulement comme mot entier : il est trop court pour être cherché ailleurs.
    parts.any(|p| p == "mdp") || WORDS.iter().any(|w| compact.contains(w))
}

/// Façon de lire ce fichier, ou `None` s'il ne doit pas être indexé.
pub fn classify(path: &str, size: u64) -> Option<Source> {
    let name = lower_name(path);
    if size == 0 || is_secret(&name) {
        return None;
    }
    let (_, ext) = name.rsplit_once('.')?;
    if let Some(kind) = Kind::from_extension(ext) {
        // « ~$rapport.docx » : verrou d'Office, pas un document.
        let fits = size <= volt_core::extraction::MAX_DOCUMENT as u64;
        let useful = kind != Kind::Image || size >= MIN_IMAGE;
        return (fits && useful && !name.starts_with("~$")).then_some(Source::Document(kind));
    }
    (size <= MAX_TEXT_FILE && TEXT.binary_search(&ext).is_ok()).then_some(Source::Text)
}

/// Une clé privée dans un fichier texte ordinaire : PEM, SSH2, PuTTY, age ou WireGuard.
pub fn contains_private_key(text: &str) -> bool {
    (text.contains("---- BEGIN") || text.contains("-----BEGIN")) && text.contains("PRIVATE KEY")
        || text.contains("PuTTY-User-Key-File-")
        || text.contains("AGE-SECRET-KEY-")
        || text.contains("[Interface]") && text.contains("PrivateKey")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_is_sorted_for_binary_search() {
        assert!(TEXT.is_sorted());
    }

    #[test]
    fn documents_and_code_are_read() {
        assert_eq!(classify(r"C:\a\Notes.TXT", 10), Some(Source::Text));
        assert_eq!(classify(r"C:\a\main.rs", 10), Some(Source::Text));
        assert_eq!(classify(r"C:\a\environnement.txt", 10), Some(Source::Text));
        assert_eq!(
            classify(r"C:\a\Rapport.PDF", 10),
            Some(Source::Document(Kind::Pdf))
        );
        let screenshot = r"C:\a\Capture d’écran 1.png";
        let image = Some(Source::Document(Kind::Image));
        assert_eq!(classify(screenshot, 80_000), image);
        assert_eq!(classify(screenshot, 900), None);
        assert_eq!(classify(r"C:\a\mdp wifi.jpg", 80_000), None);
        assert_eq!(classify(r"C:\a\film.mkv", 10), None);
        assert_eq!(classify(r"C:\a\sans-extension", 10), None);
        assert_eq!(classify(r"C:\a\~$Rapport.docx", 10), None);
        assert_eq!(classify(r"C:\a\gros.log", MAX_TEXT_FILE + 1), None);
        assert_eq!(classify(r"C:\a\vide.txt", 0), None);
    }

    #[test]
    fn secrets_are_never_read() {
        for name in [
            ".env",
            ".env.local",
            "prod.env",
            "id_rsa",
            "ID_ED25519",
            "id_rsa.txt",
            "server.key",
            "cert.PEM",
            "coffre.kdbx",
            "credentials.json",
            ".npmrc",
            "logins.json",
            "putty.ppk",
            "Chrome Passwords.csv",
            "bitwarden_export_20260101.json",
            "Mes mots de passe.txt",
            "Mots de passe.docx",
            "Mots-de-passe.pdf",
            "mots_de_passe.txt",
            "motsdepasse.txt",
            "mdp.txt",
            "Mdp wifi.xlsx",
            "passwords.md",
            "passwords.ini",
            "Bitwarden_export.pdf",
            "recovery-codes.txt",
            "Codes de récupération.txt",
            "client_secret_123.json",
            "token.json",
            ".npmrc.txt",
        ] {
            assert_eq!(classify(&format!(r"C:\a\{name}"), 10), None, "{name}");
        }
    }

    #[test]
    fn private_places_are_not_walked() {
        for dir in [
            r"C:\Users\a\.ssh",
            r"C:\p\node_modules",
            r"C:\p\.GIT",
            r"C:\Users\a\AppData\Local\Google\Chrome\User Data",
            r"C:\Users\a\AppData\Local\Google\Chrome\User Data\Default",
            r"C:\Users\a\AppData\Roaming\Mozilla\Firefox\Profiles\x",
            r"C:\Users\a\AppData",
        ] {
            assert!(skip_folder(dir), "{dir}");
        }
        assert!(!skip_folder(r"C:\Users\a\Documents"));
        assert!(!skip_folder(r"C:\Mozilla\Firefox-notes"));
    }

    #[test]
    fn private_keys_are_recognized() {
        for text in [
            "-----BEGIN OPENSSH PRIVATE KEY-----",
            "---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----",
            "PuTTY-User-Key-File-3: ssh-ed25519",
            "AGE-SECRET-KEY-1QQQ",
            "[Interface]\nPrivateKey = aaaa\n[Peer]",
        ] {
            assert!(contains_private_key(text), "{text}");
        }
        assert!(!contains_private_key("La PRIVATE KEY se garde secrète."));
        for code in ["password.rs", "credentials.py", "cmdprompt.txt"] {
            assert!(classify(&format!(r"C:\a\{code}"), 10).is_some(), "{code}");
        }
    }
}
