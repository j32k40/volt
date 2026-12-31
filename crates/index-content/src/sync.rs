//! Met l'index à jour par rapport au disque, fichier par fichier.

use crate::index::{ContentIndex, Stamp, Update};
use crate::rules::{self, Source};
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};
use volt_core::extraction::{Extracted, Kind, Unavailable};
use volt_core::files::Change;

/// Enregistre régulièrement : les premiers documents sont trouvables aussitôt, et une
/// interruption ne perd que le dernier lot. Chaque enregistrement coûte environ 0,1 s : ils
/// s'espacent, sans laisser les textes en attente remplir la mémoire.
const FIRST_COMMIT: Duration = Duration::from_secs(1);
const MAX_COMMIT: Duration = Duration::from_secs(60);
const MAX_BATCH: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    /// Il reste seulement des images à lire.
    ImagesLeft,
    /// Arrêté par `go_on`. La prochaine mise à jour reprendra le reste.
    Interrupted,
}

/// Que faire des images trouvées.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Images {
    Read,
    /// Impossible de les lire pour l'instant : garder ce qui est connu.
    Keep,
    /// Refusées par l'utilisateur : oublier ce qui est connu.
    Forget,
}

/// Étape en cours. Lire des milliers d'images prend des heures : elles laissent passer les
/// documents qui changent entre-temps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Documents,
    Images,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub indexed: usize,
    pub removed: usize,
}

/// Ce que l'index doit contenir.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub folders: &'a [PathBuf],
    /// Dossier de Volt : l'indexer changerait l'index, sans fin.
    pub skip: &'a Path,
    pub images: Images,
    /// Effacer aussi du disque les anciennes versions des documents modifiés.
    pub clean: bool,
}

/// `extract` lit un PDF, un fichier Office ou une image, dans un processus isolé, et donne
/// `None` si le document est illisible. `go_on` est
/// consulté avant chaque fichier : il peut attendre (batterie) ou arrêter. Au moins une image
/// est lue avant l'étape `Images`, pour avancer même si un document change sans arrêt.
pub fn sync(
    index: &ContentIndex,
    scope: Scope,
    extract: &dyn Fn(Kind, &[u8]) -> Extracted,
    go_on: &dyn Fn(Step) -> bool,
) -> tantivy::Result<Report> {
    let mut known = index.known()?;
    let Scope {
        folders,
        skip,
        images,
        clean,
    } = scope;
    let mut batches = Batches::new(index.update()?);
    let mut removed = 0;
    // Lire une image prend une seconde environ : tout le reste passe avant.
    let mut last: Vec<(PathBuf, Stamp)> = Vec::new();
    let mut pending: Vec<PathBuf> = folders.to_vec();
    let mut visited = HashSet::new();
    // Dossiers illisibles pour l'instant, comme ceux d'un disque débranché : leur contenu
    // déjà indexé est conservé. Celui d'un dossier devenu interdit est oublié.
    let mut unreadable: Vec<Vec<u8>> = Vec::new();

    while let Some(dir) = pending.pop() {
        if dir == skip || rules::skip_folder(&dir.to_string_lossy()) || !visited.insert(dir.clone())
        {
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                if !is_forbidden(&e) {
                    unreadable.push(path_bytes(&dir));
                }
                continue;
            }
        };
        for entry in entries {
            if !go_on(Step::Documents) {
                return batches.stop(Outcome::Interrupted, removed);
            }
            // Listage interrompu : ce qui n'a pas été vu n'est pas supprimé pour autant.
            let Ok(entry) = entry else {
                unreadable.push(path_bytes(&dir));
                break;
            };
            let path = entry.path();
            // Ne suit pas les liens : ni boucle, ni sortie du dossier choisi.
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) => {
                    if e.kind() != ErrorKind::NotFound && !is_forbidden(&e) {
                        unreadable.push(path_bytes(&path));
                    }
                    continue;
                }
            };
            if is_unwanted(&meta) {
                continue;
            }
            if meta.is_dir() {
                pending.push(path);
                continue;
            }
            let Some(source) = rules::classify(&path.to_string_lossy(), meta.len()) else {
                continue;
            };
            let is_image = source == Source::Document(Kind::Image);
            if is_image && images != Images::Read {
                if images == Images::Keep {
                    known.remove(&path_bytes(&path));
                }
                continue;
            }
            let stamp = stamp(&meta);
            if known.remove(&path_bytes(&path)) == Some(stamp) {
                continue;
            }
            if is_image {
                last.push((path, stamp));
            } else {
                batches.put(&path, stamp, read(&path, source, extract))?;
            }
        }
    }
    // Un disque retiré en cours de route donne les mêmes erreurs que des fichiers
    // supprimés : seul un dossier choisi encore lisible permet de conclure.
    let gone = folders
        .iter()
        .filter(|dir| fs::read_dir(dir).is_err_and(|e| !is_forbidden(&e)));
    unreadable.extend(gone.map(|dir| path_bytes(dir)));
    for path in known.into_keys() {
        if !unreadable.iter().any(|dir| is_inside(&path, dir)) {
            batches.update.remove(&path);
            removed += 1;
        }
    }
    // Sans changement, ne rien écrire : cela réveillerait la surveillance du dossier
    // s'il contient aussi l'index.
    if batches.indexed + removed > 0 {
        batches.commit()?;
    }
    if removed > 0 || clean {
        batches.update.erase_removed()?;
        batches.update = index.update()?;
    }
    for (n, (path, stamp)) in last.into_iter().enumerate() {
        let step = if n == 0 {
            Step::Documents
        } else {
            Step::Images
        };
        if !go_on(step) {
            return batches.stop(Outcome::ImagesLeft, removed);
        }
        let text = read(&path, Source::Document(Kind::Image), extract);
        batches.put(&path, stamp, text)?;
    }
    if batches.waiting > 0 {
        batches.commit()?;
    }
    Ok(Report {
        outcome: Outcome::Complete,
        indexed: batches.indexed,
        removed,
    })
}

/// Textes ajoutés à l'index, enregistrés par lots.
struct Batches<'a> {
    update: Update<'a>,
    indexed: usize,
    waiting: usize,
    pause: Duration,
    last_commit: Instant,
}

impl<'a> Batches<'a> {
    fn new(update: Update<'a>) -> Self {
        Self {
            update,
            indexed: 0,
            waiting: 0,
            pause: FIRST_COMMIT,
            last_commit: Instant::now(),
        }
    }

    fn put(&mut self, path: &Path, stamp: Stamp, text: Extracted) -> tantivy::Result<()> {
        // Un document illisible est retenu avec un texte vide : il ne sera pas
        // réessayé tant qu'il n'a pas changé.
        let Ok(text) = text else {
            return Ok(());
        };
        self.update
            .put(&path_bytes(path), stamp, &text.unwrap_or_default())?;
        self.indexed += 1;
        self.waiting += 1;
        if self.waiting >= MAX_BATCH || self.last_commit.elapsed() >= self.pause {
            self.commit()?;
            self.pause = (self.pause * 2).min(MAX_COMMIT);
        }
        Ok(())
    }

    fn commit(&mut self) -> tantivy::Result<()> {
        self.update.commit()?;
        self.waiting = 0;
        self.last_commit = Instant::now();
        Ok(())
    }

    fn stop(mut self, outcome: Outcome, removed: usize) -> tantivy::Result<Report> {
        self.commit()?;
        Ok(Report {
            outcome,
            indexed: self.indexed,
            removed,
        })
    }
}

/// Vrai si ce changement dans `folder`, l'un des dossiers choisis, peut modifier l'index :
/// le reste ne déclenche rien.
pub fn concerns(
    index: &ContentIndex,
    folder: &Path,
    skip: &Path,
    images: bool,
    change: &Change,
) -> bool {
    let wanted = |path: &Path| {
        !path.starts_with(skip)
            // Ce qui est au-dessus du dossier choisi ne compte pas : l'utilisateur a pu
            // en choisir un dans AppData.
            && !path
                .ancestors()
                .take_while(|dir| dir.starts_with(folder))
                .any(|dir| rules::skip_folder(&dir.to_string_lossy()))
    };
    // La taille n'est pas connue ici : celle-ci est acceptée pour tous les genres.
    let readable = |path: &Path| {
        rules::classify(&path.to_string_lossy(), rules::MIN_IMAGE)
            .is_some_and(|source| images || source != Source::Document(Kind::Image))
    };
    let arrived = |path: &Path| {
        wanted(path) && (readable(path) || fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()))
    };
    match change {
        Change::Modified(path) => wanted(path) && readable(path),
        Change::Added(path) => arrived(path),
        Change::Removed(path) => index.knows(&path_bytes(path)),
        Change::Renamed(from, to) => index.knows(&path_bytes(from)) || arrived(to),
    }
}

fn stamp(meta: &Metadata) -> Stamp {
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    Stamp {
        modified: modified.map_or(0, |d| d.as_millis() as u64),
        size: meta.len(),
    }
}

fn read(path: &Path, source: Source, extract: &dyn Fn(Kind, &[u8]) -> Extracted) -> Extracted {
    let max = match source {
        Source::Text => rules::MAX_TEXT_FILE,
        Source::Document(_) => volt_core::extraction::MAX_DOCUMENT as u64,
    };
    let mut bytes = Vec::new();
    // Le fichier peut grandir pendant la lecture : la limite s'applique ici aussi.
    fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| Unavailable)?;
    if bytes.len() as u64 > max {
        return Ok(None);
    }
    let text = match source {
        Source::Text => decode(&bytes),
        Source::Document(kind) => extract(kind, &bytes)?,
    };
    Ok(text.filter(|t| !rules::contains_private_key(t)))
}

/// UTF-8, UTF-16 avec marque, ou Windows-1252. `None` pour un fichier binaire.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return Some(encoding.decode(bytes).0.into_owned());
    }
    if bytes.contains(&0) {
        return None;
    }
    Some(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    })
}

fn is_forbidden(e: &std::io::Error) -> bool {
    e.kind() == ErrorKind::PermissionDenied
}

/// Vrai si `path` est `dir` ou se trouve dedans. « D:\\Notes » ne couvre pas « D:\\Notes2 ».
pub fn is_inside(path: &[u8], dir: &[u8]) -> bool {
    path.strip_prefix(dir).is_some_and(|rest| {
        rest.is_empty() || is_separator(rest[0]) || dir.last().is_some_and(|b| is_separator(*b))
    })
}

fn is_separator(byte: u8) -> bool {
    matches!(byte, b'\\' | b'/')
}

#[cfg(windows)]
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    volt_core::wtf8::from_wide(&path.as_os_str().encode_wide().collect::<Vec<_>>())
}

#[cfg(not(windows))]
fn path_bytes(path: &Path) -> Vec<u8> {
    path.as_os_str().as_encoded_bytes().to_vec()
}

/// Fichiers cachés, système, liens, et fichiers « en ligne seulement » : lire ces
/// derniers déclencherait leur téléchargement.
#[cfg(windows)]
fn is_unwanted(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    let unwanted = HIDDEN | SYSTEM | OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS;
    // `is_symlink` couvre aussi les jonctions, mais pas les dossiers OneDrive, qui
    // sont des points d'analyse ordinaires à parcourir.
    meta.is_symlink() || meta.file_attributes() & unwanted != 0
}

#[cfg(not(windows))]
fn is_unwanted(meta: &Metadata) -> bool {
    meta.is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn sync(
        index: &ContentIndex,
        folders: &[PathBuf],
        skip: &Path,
        extract: &dyn Fn(Kind, &[u8]) -> Extracted,
        go_on: &dyn Fn() -> bool,
    ) -> tantivy::Result<Report> {
        let scope = Scope {
            folders,
            skip,
            images: Images::Read,
            clean: false,
        };
        super::sync(index, scope, extract, &|_| go_on())
    }

    fn all(index: &ContentIndex, dir: &Path) -> Report {
        sync(
            index,
            &[dir.join("docs")],
            &dir.join("index"),
            &|_, b| Ok(Some(String::from_utf8_lossy(b).into())),
            &|| true,
        )
        .unwrap()
    }

    fn found(index: &ContentIndex, q: &str) -> Vec<String> {
        let mut names: Vec<_> = index
            .search(q, 10)
            .unwrap()
            .iter()
            .map(|h| {
                String::from_utf8_lossy(&h.path)
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        names.sort();
        names
    }

    fn setup() -> (tempfile::TempDir, ContentIndex) {
        let tmp = tempfile::tempdir().unwrap();
        let docs = tmp.path().join("docs");
        fs::create_dir_all(docs.join("sous/.ssh")).unwrap();
        fs::write(docs.join("a.txt"), "Réunion budgétaire de janvier").unwrap();
        fs::write(docs.join("sous/b.md"), "La réunion est annulée").unwrap();
        fs::write(docs.join("c.pdf"), "contrat réunion").unwrap();
        fs::write(docs.join("latin.txt"), b"d\xE9j\xE0 r\xE9union").unwrap();
        fs::write(docs.join(".env"), "reunion=secret").unwrap();
        fs::write(docs.join("sous/.ssh/config.txt"), "reunion").unwrap();
        fs::write(
            docs.join("cle.txt"),
            "reunion\n-----BEGIN RSA PRIVATE KEY-----",
        )
        .unwrap();
        fs::write(docs.join("binaire.txt"), b"reunion\0").unwrap();
        let index = ContentIndex::open(&tmp.path().join("index")).unwrap();
        (tmp, index)
    }

    #[test]
    fn finds_words_prefixes_and_excerpts_but_no_secret() {
        let (tmp, index) = setup();
        all(&index, tmp.path());
        assert_eq!(
            found(&index, "reunion"),
            ["a.txt", "b.md", "c.pdf", "latin.txt"]
        );
        assert_eq!(found(&index, "réunion budg"), ["a.txt"]);
        assert_eq!(found(&index, "budg reunion"), Vec::<String>::new());
        assert!(found(&index, "").is_empty() && found(&index, "!?").is_empty());
        assert_eq!(
            index.search("janvier", 5).unwrap()[0].excerpt,
            "Réunion budgétaire de janvier"
        );
    }

    #[test]
    fn only_changes_are_read_again() {
        let (tmp, index) = setup();
        let first = all(&index, tmp.path());
        assert_eq!((first.indexed, first.removed), (6, 0));
        let again = all(&index, tmp.path());
        assert_eq!((again.indexed, again.removed), (0, 0));
        fs::write(tmp.path().join("docs/a.txt"), "tout autre chose").unwrap();
        fs::remove_file(tmp.path().join("docs/c.pdf")).unwrap();
        let changed = all(&index, tmp.path());
        assert_eq!((changed.indexed, changed.removed), (1, 1));
        assert_eq!(found(&index, "reunion"), ["b.md", "latin.txt"]);
    }

    #[test]
    fn interruption_keeps_the_index_usable() {
        let (tmp, index) = setup();
        let left = Cell::new(3);
        let r = sync(
            &index,
            &[tmp.path().join("docs")],
            Path::new(""),
            &|_, _| Ok(None),
            &|| {
                left.set(left.get() - 1);
                left.get() > 0
            },
        );
        assert_eq!(r.unwrap().outcome, Outcome::Interrupted);
        assert_eq!(all(&index, tmp.path()).outcome, Outcome::Complete);
        assert_eq!(found(&index, "annulee"), ["b.md"]);
    }

    #[test]
    fn a_failing_sandbox_does_not_condemn_the_document() {
        let (tmp, index) = setup();
        let docs = [tmp.path().join("docs")];
        sync(
            &index,
            &docs,
            Path::new(""),
            &|_, _| Err(Unavailable),
            &|| true,
        )
        .unwrap();
        assert_eq!(found(&index, "contrat"), Vec::<String>::new());
        // Le document n'a pas changé, mais il est réessayé.
        assert_eq!(all(&index, tmp.path()).indexed, 1);
        assert_eq!(found(&index, "contrat"), ["c.pdf"]);
        // Un document vraiment illisible, lui, n'est lu qu'une fois.
        fs::write(docs[0].join("d.pdf"), "abime").unwrap();
        let unreadable = || sync(&index, &docs, Path::new(""), &|_, _| Ok(None), &|| true).unwrap();
        assert_eq!((unreadable().indexed, unreadable().indexed), (1, 0));
    }

    #[test]
    fn images_are_read_last_and_forgotten_when_unwanted() {
        let (tmp, index) = setup();
        let docs = [tmp.path().join("docs")];
        fs::write(docs[0].join("0.png"), [b'a'; 5_000]).unwrap();
        fs::write(docs[0].join("icone.png"), b"petite").unwrap();
        let order = RefCell::new(Vec::new());
        let read = |images| {
            let scope = Scope {
                folders: &docs,
                skip: Path::new(""),
                images,
                clean: false,
            };
            let extract = |kind, _: &[u8]| {
                order.borrow_mut().push(kind);
                Ok(Some("facture".into()))
            };
            super::sync(&index, scope, &extract, &|_| true).unwrap()
        };
        let on = || read(Images::Read).indexed;
        assert_eq!((on(), on()), (7, 0));
        assert_eq!(*order.borrow(), [Kind::Pdf, Kind::Image]);
        assert_eq!(found(&index, "facture"), ["0.png", "c.pdf"]);
        assert_eq!(
            (read(Images::Keep).removed, found(&index, "facture").len()),
            (0, 2)
        );
        let off = read(Images::Forget);
        assert_eq!((off.indexed, off.removed), (0, 1));
        assert_eq!(found(&index, "facture"), ["c.pdf"]);
    }

    #[test]
    fn a_missing_folder_does_not_erase_its_documents() {
        let (tmp, index) = setup();
        all(&index, tmp.path());
        fs::rename(tmp.path().join("docs"), tmp.path().join("debranche")).unwrap();
        assert_eq!(all(&index, tmp.path()).removed, 0);
        assert_eq!(found(&index, "annulee"), ["b.md"]);
        // Un dossier retiré des réglages, lui, est oublié.
        let r = sync(&index, &[], Path::new(""), &|_, _| Ok(None), &|| true).unwrap();
        assert_eq!((r.removed, index.len()), (6, 0));
    }

    #[test]
    fn a_disk_removed_while_reading_does_not_erase_its_documents() {
        let (tmp, index) = setup();
        all(&index, tmp.path());
        let (docs, away) = (tmp.path().join("docs"), tmp.path().join("debranche"));
        // Le disque disparaît juste après le début du listage.
        let first = Cell::new(true);
        let r = sync(
            &index,
            std::slice::from_ref(&docs),
            Path::new(""),
            &|_, _| Ok(None),
            &|| {
                if first.take() {
                    fs::rename(&docs, &away).unwrap();
                }
                true
            },
        );
        assert_eq!(r.unwrap().removed, 0);
        assert_eq!(index.len(), 6);
    }

    #[test]
    fn a_removed_text_leaves_the_disk() {
        let (tmp, index) = setup();
        let secret = tmp.path().join("docs/secret.txt");
        let word = "zyzomys";
        fs::write(&secret, word).unwrap();
        all(&index, tmp.path());
        let on_disk = || {
            let files = fs::read_dir(tmp.path().join("index")).unwrap().flatten();
            files
                .filter(|f| {
                    let bytes = fs::read(f.path()).unwrap();
                    bytes.windows(word.len()).any(|w| w == word.as_bytes())
                })
                .count()
        };
        assert!(on_disk() > 0);
        fs::remove_file(&secret).unwrap();
        assert_eq!(all(&index, tmp.path()).removed, 1);
        assert_eq!(on_disk(), 0);
        assert_eq!(found(&index, "annulee"), ["b.md"]);
    }

    #[test]
    fn a_removed_text_leaves_the_disk_while_parts_are_merged() {
        // Huit parties de même taille : tantivy les regroupe au moment de l'effacement.
        let filler = "mot ".repeat(3000);
        for _ in 0..6 {
            let tmp = tempfile::tempdir().unwrap();
            let docs = tmp.path().join("docs");
            fs::create_dir(&docs).unwrap();
            let index = ContentIndex::open(&tmp.path().join("index")).unwrap();
            for part in 0..7 {
                for n in 0..20 {
                    fs::write(docs.join(format!("{part}-{n}.txt")), &filler).unwrap();
                }
                fs::write(docs.join(format!("{part}.txt")), format!("zyzomys{part}")).unwrap();
                all(&index, tmp.path());
            }
            fs::write(docs.join("dernier.txt"), "nouveau").unwrap();
            fs::remove_file(docs.join("1.txt")).unwrap();
            assert_eq!(all(&index, tmp.path()).removed, 1);
            for file in fs::read_dir(tmp.path().join("index")).unwrap().flatten() {
                let bytes = fs::read(file.path()).unwrap();
                assert!(!bytes.windows(8).any(|w| w == b"zyzomys1"));
            }
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_now_forbidden_is_forgotten() {
        use std::os::unix::fs::PermissionsExt;
        let (tmp, index) = setup();
        all(&index, tmp.path());
        let sub = tmp.path().join("docs/sous");
        let allow = |mode| fs::set_permissions(&sub, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o000);
        // L'administrateur, lui, lit tout : l'essai n'aurait pas de sens.
        let forbidden = fs::read_dir(&sub).is_err();
        let removed = all(&index, tmp.path()).removed;
        allow(0o755);
        assert!(!forbidden || removed == 1);
    }

    #[test]
    fn a_folder_does_not_cover_its_namesakes() {
        assert!(is_inside(br"D:\Notes", br"D:\Notes"));
        assert!(is_inside(br"D:\Notes\a.txt", br"D:\Notes"));
        assert!(is_inside(br"D:\Notes\a.txt", br"D:\"));
        assert!(!is_inside(br"D:\Notes2\a.txt", br"D:\Notes"));
    }

    #[test]
    fn a_document_does_not_wait_for_all_the_images() {
        let (tmp, index) = setup();
        let docs = [tmp.path().join("docs")];
        for n in 0..10 {
            fs::write(docs[0].join(format!("{n}.png")), vec![n; 5_000]).unwrap();
        }
        let read = Cell::new(0);
        let pass = |clean| {
            let scope = Scope {
                folders: &docs,
                skip: Path::new(""),
                images: Images::Read,
                clean,
            };
            let extract = |kind, _: &[u8]| {
                read.set(read.get() + usize::from(kind == Kind::Image));
                Ok(Some("facture".into()))
            };
            // Un document change pendant la lecture des images.
            super::sync(&index, scope, &extract, &|step| step == Step::Documents).unwrap()
        };
        assert_eq!((pass(true).outcome, read.get()), (Outcome::ImagesLeft, 1));
        fs::write(docs[0].join("nouveau.txt"), "urgent").unwrap();
        fs::remove_file(docs[0].join("a.txt")).unwrap();
        let second = pass(false);
        assert_eq!((second.removed, read.get()), (1, 2));
        assert_eq!(found(&index, "urgent"), ["nouveau.txt"]);
        while pass(false).outcome == Outcome::ImagesLeft {}
        assert_eq!(read.get(), 10);
    }

    #[test]
    fn choosing_the_whole_profile_does_not_loop() {
        let (tmp, index) = setup();
        let all = [tmp.path().to_owned()];
        let skip = tmp.path().join("index");
        let again = || sync(&index, &all, &skip, &|_, _| Ok(None), &|| true).unwrap();
        assert!(again().indexed > 0);
        // L'index lui-même (« meta.json ») n'est pas lu, et rien n'est réécrit.
        let meta = || fs::metadata(skip.join("meta.json")).unwrap().modified();
        let before = meta().unwrap();
        assert_eq!(again().indexed, 0);
        assert_eq!(meta().unwrap(), before);

        let docs = tmp.path().join("docs");
        let concerned = |change| concerns(&index, tmp.path(), &skip, true, &change);
        assert!(concerned(Change::Modified(docs.join("a.txt"))));
        assert!(concerned(Change::Removed(docs.join("a.txt"))));
        assert!(concerned(Change::Removed(docs.join("sous"))));
        assert!(concerned(Change::Added(docs.join("sous"))));
        assert!(concerned(Change::Renamed(
            docs.join("a.txt"),
            docs.join("a.zip")
        )));
        assert!(!concerned(Change::Modified(skip.join("meta.json"))));
        assert!(!concerned(Change::Modified(docs.join("film.mkv"))));
        assert!(!concerned(Change::Removed(docs.join("a.tx"))));
        assert!(!concerned(Change::Added(docs.join("sous/.ssh/config.txt"))));

        let photo = Change::Modified(docs.join("photo.png"));
        assert!(concerns(&index, tmp.path(), &skip, true, &photo));
        assert!(!concerns(&index, tmp.path(), &skip, false, &photo));

        // Un dossier choisi dans AppData est suivi comme un autre.
        let chosen = tmp.path().join("AppData/Local/Notes");
        let note = Change::Modified(chosen.join("a.txt"));
        assert!(concerns(&index, &chosen, &skip, true, &note));
        assert!(!concerned(note));
    }

    #[test]
    fn a_damaged_index_is_rebuilt() {
        let (tmp, index) = setup();
        all(&index, tmp.path());
        drop(index);
        let dir = tmp.path().join("index");
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            if entry
                .path()
                .extension()
                .is_some_and(|e| e == "store" || e == "term")
            {
                fs::write(entry.path(), b"abime").unwrap();
            }
        }
        let index = ContentIndex::open(&dir).unwrap();
        assert!(index.is_empty());
        assert_eq!(all(&index, tmp.path()).indexed, 6);
        drop(index);
        assert_eq!(ContentIndex::open(&dir).unwrap().len(), 6);
    }
}
