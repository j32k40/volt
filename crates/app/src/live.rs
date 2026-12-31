//! Extensions qui interrogent Windows : fenêtres, programmes, favoris, jeux, dossiers.
//!
//! Tout se passe sur un fil à part : un disque lent ne retarde pas les autres résultats.

use crate::content::Meaning;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use volt::engine::{Action, IconKey, Item, Live, looks_like_path};
use volt_core::fuzzy::Fuzzy;
use volt_core::lang::Texts;
use volt_core::text;
use volt_platform_windows::{com::Com, network, sound, system, tasks};
use volt_tools::bookmarks::{self, Bookmark};

/// Favoris et jeux sont relus s'ils l'ont été il y a plus longtemps.
const MAX_AGE: Duration = Duration::from_secs(60);
const MAX_BOOKMARKS: usize = 3;
const MAX_ROWS: usize = 40;
/// Une ou deux lettres se trouvent dans presque tous les favoris.
const MIN_QUERY: usize = 3;
/// Un fichier de favoris plus gros est ignoré.
const MAX_FILE: u64 = 64 << 20;

pub struct Tools {
    bookmarks: Fresh<Bookmark>,
    games: Fresh<(u32, String)>,
}

/// Liste relue de temps en temps.
struct Fresh<T> {
    list: Vec<T>,
    at: Option<Instant>,
}

impl<T> Fresh<T> {
    const fn new() -> Self {
        Self {
            list: Vec::new(),
            at: None,
        }
    }

    fn get(&mut self, read: impl FnOnce() -> Vec<T>) -> &[T] {
        if self.at.is_none_or(|at| at.elapsed() > MAX_AGE) {
            self.list = read();
            self.at = Some(Instant::now());
        }
        &self.list
    }
}

impl Tools {
    pub const fn new() -> Self {
        Self {
            bookmarks: Fresh::new(),
            games: Fresh::new(),
        }
    }

    pub fn answer(&mut self, query: &str, disabled: &[String], t: &'static Texts) -> Live {
        let query = query.trim();
        let mut live = Live::default();
        if let Some((tool, rest)) = volt_tools::called(query, disabled) {
            live.first = match tool.id {
                "windows" => windows(rest, t),
                "kill" => programs(rest, t),
                "bookmarks" => self.bookmarks(rest, MAX_ROWS, t),
                "ssh" => hosts(rest, t),
                "ip" if rest.is_empty() => addresses(t),
                "games" => self.games(rest, MAX_ROWS, t),
                "volume" if rest.is_empty() => volume(t),
                _ => Vec::new(),
            };
            // Le fil de la recherche par le sens répond lui-même.
            live.done = tool.id != "meaning";
            return live;
        }
        if looks_like_path(query) {
            live.first = typed_path(query).map_or_else(Vec::new, |path| folder(&path, t));
            live.done = true;
            return live;
        }
        if query.chars().count() >= MIN_QUERY {
            let on = |id: &str| !disabled.iter().any(|d| d == id);
            if on("games") {
                live.more = self.games(query, MAX_BOOKMARKS, t);
            }
            if on("bookmarks") {
                live.more.extend(self.bookmarks(query, MAX_BOOKMARKS, t));
            }
        }
        live
    }

    fn bookmarks(&mut self, query: &str, limit: usize, t: &'static Texts) -> Vec<Item> {
        let words = text::fold(query);
        let words: Vec<&str> = words.split_whitespace().collect();
        let matches = |b: &&Bookmark| {
            let name = text::fold(&b.name);
            words.iter().all(|w| begins(&name, w)) || {
                let url = b.url.to_lowercase();
                words.iter().all(|w| begins(&name, w) || begins(&url, w))
            }
        };
        let all = self.bookmarks.get(read_bookmarks);
        let found = all.iter().filter(matches).take(limit);
        found
            .map(|b| {
                let action = Action::OpenUrl(b.url.clone());
                item(&b.name, &b.url, t.tag_bookmark, action)
            })
            .collect()
    }

    fn games(&mut self, query: &str, limit: usize, t: &'static Texts) -> Vec<Item> {
        let mut fuzzy = Fuzzy::new(query);
        let mut found: Vec<_> = self
            .games
            .get(read_games)
            .iter()
            .filter_map(|(id, name)| match query {
                "" => Some((0, id, name)),
                _ => Some((fuzzy.score(name)?, id, name)),
            })
            .collect();
        found.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
        let found = found.into_iter().take(limit);
        found
            .map(|(_, id, name)| item(name, "Steam", t.tag_game, Action::Game(*id)))
            .collect()
    }
}

/// Réponse d'une recherche par le sens, avec l'avancement tant que tout n'est pas prêt.
pub fn meaning(answer: Meaning, t: &'static Texts) -> Live {
    let say = |title: &str, about: &str| item(title, about, t.tag_content, Action::Nothing);
    let alone = |title| Live {
        first: vec![say(title, "")],
        done: true,
        ..Live::default()
    };
    let (found, ready, total) = match answer {
        Meaning::Found {
            found,
            ready,
            total,
        } => (found, ready, total),
        Meaning::NotReady => return alone(t.meaning_not_ready),
        Meaning::Broken => return alone(t.meaning_failed),
    };
    let progress = format!("{} {ready} / {total}", t.meaning_ready);
    let mut first: Vec<Item> = found
        .into_iter()
        .map(|p| {
            let path = String::from_utf8_lossy(&p.path).into_owned();
            let name = path.rsplit('\\').next().unwrap_or(&path);
            Item {
                icon: Some(IconKey::of_file(name)),
                hints: t.hints,
                ..item(name, &p.excerpt, t.tag_content, Action::Open(p.path))
            }
        })
        .collect();
    match (first.is_empty(), ready) {
        (true, 0) => first.push(say(t.meaning_empty, &progress)),
        (true, _) => first.push(say(t.meaning_none, &progress)),
        (false, _) if ready < total => first.push(say(&progress, "")),
        _ => {}
    }
    Live {
        first,
        done: true,
        ..Live::default()
    }
}

/// Vrai si un mot de `text` commence par `word`.
fn begins(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric())
        .any(|t| t.starts_with(word))
}

fn item(title: &str, subtitle: &str, tag: &'static str, action: Action) -> Item {
    Item {
        title: text::shorten(&text::display_safe(title), 80),
        subtitle: text::display_safe(subtitle),
        tag,
        action,
        icon: None,
        hints: "",
    }
}

fn windows(query: &str, t: &'static Texts) -> Vec<Item> {
    let mut fuzzy = Fuzzy::new(query);
    let mut found: Vec<(u32, Item)> = tasks::windows()
        .into_iter()
        .filter_map(|w| {
            let program = String::from_utf8_lossy(&w.program).into_owned();
            let program = program.rsplit('\\').next().unwrap_or("");
            let score = match query {
                "" => 0,
                _ => fuzzy.score(&w.title).max(fuzzy.score(program))?,
            };
            let action = Action::Switch(w.window.raw());
            let item = Item {
                icon: Some(IconKey::Program(w.program.clone())),
                hints: t.hints_window,
                ..item(&w.title, program, t.tag_window, action)
            };
            Some((score, item))
        })
        .collect();
    // À score égal, la plus récemment utilisée reste devant.
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().take(MAX_ROWS).map(|(_, i)| i).collect()
}

fn programs(query: &str, t: &'static Texts) -> Vec<Item> {
    let mut fuzzy = Fuzzy::new(query);
    let all = tasks::programs().unwrap_or_default();
    let mut found: Vec<(u32, Item)> = all
        .into_iter()
        .filter_map(|(name, pids)| {
            let score = match query {
                "" => 0,
                _ => fuzzy.score(&name)?,
            };
            let title = format!("{} {name}", t.stop_program);
            let about = format!("{} {}", pids.len(), t.running);
            Some((
                score,
                item(&title, &about, t.tag_run, Action::Stop(name, pids)),
            ))
        })
        .collect();
    found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    found.into_iter().take(MAX_ROWS).map(|(_, i)| i).collect()
}

fn hosts(query: &str, t: &'static Texts) -> Vec<Item> {
    let config = folder_of("USERPROFILE").map(|home| home.join(r".ssh\config"));
    let text = config.and_then(|path| fs::read_to_string(path).ok());
    let mut hosts = bookmarks::ssh_hosts(&text.unwrap_or_default());
    hosts.retain(|host| host.to_lowercase().contains(&query.to_lowercase()));
    // Un nom complet, même absent du fichier.
    if hosts.is_empty() && bookmarks::is_host(query) {
        hosts.push(query.into());
    }
    hosts
        .into_iter()
        .take(MAX_ROWS)
        .map(|host| {
            let title = format!("{} {host}", t.connect_to);
            item(&title, "SSH", t.tag_run, Action::Ssh(host))
        })
        .collect()
}

fn addresses(t: &'static Texts) -> Vec<Item> {
    let all = network::addresses().unwrap_or_default();
    all.into_iter()
        .take(MAX_ROWS)
        .map(|(card, ip)| {
            let ip = ip.to_string();
            item(&ip, &card, t.tag_copy, Action::Copy(ip.clone().into()))
        })
        .collect()
}

fn volume(t: &'static Texts) -> Vec<Item> {
    let level = Com::init().and_then(|_com| sound::volume());
    let show = |level| {
        let title = format!("{} : {level} %", t.volume_now);
        item(&title, "", t.tag_command, Action::Nothing)
    };
    level.ok().map(show).into_iter().collect()
}

/// Dossier d'une variable de Windows.
fn folder_of(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// Chemin tapé dans la barre : « C:\… », « ~\… » ou « %APPDATA%\… ». Les partages réseau
/// n'en font pas partie : un serveur absent bloquerait la recherche.
fn typed_path(query: &str) -> Option<String> {
    let query = query.replace('/', "\\");
    let path = if let Some(rest) = query.strip_prefix('~') {
        (rest.is_empty() || rest.starts_with('\\'))
            .then(|| format!("{}{rest}", std::env::var("USERPROFILE").unwrap_or_default()))?
    } else if let Some((name, rest)) = query.strip_prefix('%').and_then(|r| r.split_once('%')) {
        format!("{}{rest}", std::env::var(name).ok()?)
    } else {
        query
    };
    let bytes = path.as_bytes();
    let local = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    local.then_some(path)
}

/// Contenu du dossier tapé, limité aux noms qui commencent par ce qui suit la dernière barre.
fn folder(path: &str, t: &'static Texts) -> Vec<Item> {
    let (dir, start) = path.rsplit_once('\\').unwrap_or((path, ""));
    let dir = PathBuf::from(format!("{dir}\\"));
    let start = text::fold(start);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<(bool, String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            text::fold(&name)
                .starts_with(&start)
                .then(|| (!is_dir, name, entry.path()))
        })
        .collect();
    found.sort_by_key(|(file, name, _)| (*file, text::fold(name)));
    let bytes = |p: &Path| volt_index_names::scan::to_bytes(p.as_os_str());
    let mut rows = Vec::new();
    if start.is_empty() {
        rows.push((dir.to_string_lossy().into_owned(), dir.clone(), true));
    }
    rows.extend(found.into_iter().map(|(file, name, p)| (name, p, !file)));
    rows.into_iter()
        .take(MAX_ROWS)
        .map(|(name, path, is_dir)| {
            let icon = match is_dir {
                true => IconKey::Folder,
                false => IconKey::of_file(&name),
            };
            Item {
                icon: Some(icon),
                hints: t.hints,
                ..item(&name, "", t.tag_file, Action::Open(bytes(&path)))
            }
        })
        .collect()
}

fn read_file(path: &Path) -> Option<Vec<u8>> {
    let small = fs::metadata(path).ok()?.len() <= MAX_FILE;
    small.then(|| fs::read(path).ok())?
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).collect()
}

fn read_bookmarks() -> Vec<Bookmark> {
    let mut out = Vec::new();
    if let Some(local) = folder_of("LOCALAPPDATA") {
        for browser in [
            r"Google\Chrome",
            r"Microsoft\Edge",
            r"BraveSoftware\Brave-Browser",
            "Vivaldi",
            "Chromium",
        ] {
            for profile in children(&local.join(browser).join("User Data")) {
                let file = read_file(&profile.join("Bookmarks"));
                out.extend(file.map(|f| bookmarks::chromium(&f)).unwrap_or_default());
            }
        }
    }
    if let Some(roaming) = folder_of("APPDATA") {
        let opera = read_file(&roaming.join(r"Opera Software\Opera Stable\Bookmarks"));
        out.extend(opera.map(|f| bookmarks::chromium(&f)).unwrap_or_default());
        for profile in children(&roaming.join(r"Mozilla\Firefox\Profiles")) {
            // Le nom commence par la date : la dernière sauvegarde est la plus grande.
            let latest = children(&profile.join("bookmarkbackups")).into_iter().max();
            let file = latest.and_then(|path| read_file(&path));
            out.extend(file.map(|f| bookmarks::firefox(&f)).unwrap_or_default());
        }
    }
    out.sort_by(|a, b| a.url.cmp(&b.url));
    out.dedup_by(|a, b| a.url == b.url);
    out.sort_by_key(|b| b.name.chars().count());
    out
}

fn read_games() -> Vec<(u32, String)> {
    let Some(steam) = system::steam_folder().map(PathBuf::from) else {
        return Vec::new();
    };
    let text = |path: &Path| {
        let file = read_file(path).unwrap_or_default();
        String::from_utf8_lossy(&file).into_owned()
    };
    let libraries = text(&steam.join(r"steamapps\libraryfolders.vdf"));
    let mut folders: Vec<PathBuf> = bookmarks::steam_values(&libraries, "path")
        .into_iter()
        .map(PathBuf::from)
        .collect();
    if folders.is_empty() {
        folders.push(steam);
    }
    let mut out = Vec::new();
    for file in folders.iter().flat_map(|f| children(&f.join("steamapps"))) {
        if file.extension().is_none_or(|e| e != "acf") {
            continue;
        }
        let manifest = text(&file);
        let one = |key| bookmarks::steam_values(&manifest, key).into_iter().next();
        if let (Some(id), Some(name)) = (one("appid").and_then(|id| id.parse().ok()), one("name")) {
            out.push((id, name));
        }
    }
    out
}
