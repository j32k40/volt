//! Fils de travail. Celui de la recherche ne fait rien qui puisse le bloquer : les
//! icônes, la liste des applis, les lancements et le contenu ont chacun le leur.

use crate::content::{Content, Meaning, Wanted};
use crate::live::{self, Tools};
use crate::names::Names;
use crate::sense::Sense;
use crate::storage::Storage;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use volt::engine::{
    Action, FILE_CANDIDATES, FileHit, IconKey, Item, Live, MIN_MEANING, Passage, Running, Sources,
};
use volt_core::apps::App;
use volt_core::config::Config;
use volt_core::extraction::{Kind, MAX_DOCUMENT};
use volt_core::history::{History, MAX_TEXT};
use volt_core::lang::Texts;
use volt_core::usage::Usage;
use volt_platform_windows::sandbox::{Extractor, Failure, Limits};
use volt_platform_windows::{
    Result, apps, clipboard, com::Com, icon, icon::Icon, input, shell, sound, system, tasks,
    typing, window::Window,
};

const ICON_SIZE: i32 = 56;
const MAX_ICONS: usize = 256;
/// La liste des applis est relue si la dernière lecture est plus ancienne.
const APPS_MAX_AGE: Duration = Duration::from_secs(60);
/// Une ou deux lettres se trouvent dans presque tous les documents.
const MIN_CONTENT_QUERY: usize = 3;

/// Une phrase n'est comprise qu'une fois finie : attendre une pause dans la frappe évite de
/// calculer chaque lettre.
const TYPING_PAUSE: Duration = Duration::from_millis(300);
/// Le modèle reste chargé ce temps après une recherche par le sens.
const KEEP_SENSE: Duration = Duration::from_secs(120);
/// Attente au plus du texte d'une image copiée.
const IMAGE_TIME: Duration = Duration::from_secs(20);

pub enum Request {
    /// La barre vient de s'ouvrir : bon moment pour actualiser les applis.
    Opened,
    Search(u64, String),
    Run(Action),
    /// Réglages modifiés, à enregistrer et à appliquer.
    Configure(Box<Config>, &'static Texts),
    /// Relire les disques : le service NTFS vient de changer.
    Reread,
    /// Réponses des autres fils de travail.
    Apps(Vec<App>),
    Passages(u64, Vec<Passage>),
    Live(u64, Live),
    /// Ce minuteur arrive à son terme.
    Rang(u64),
    Used(String),
    /// Texte que l'utilisateur vient de copier, dans n'importe quelle appli.
    Copied(String),
    /// Retirer ce texte de l'historique.
    Forget(String),
    /// Volt se ferme : répondre quand tout ce qui précède est fait.
    Quit(Sender<()>),
}

/// Laisse finir ce qui a déjà été demandé, comme oublier un texte de l'historique.
pub fn finish(requests: &Sender<Request>) {
    const LIMIT: Duration = Duration::from_secs(3);
    let (tx, rx) = channel();
    if requests.send(Request::Quit(tx)).is_ok() {
        let _ = rx.recv_timeout(LIMIT);
    }
}

pub enum Reply {
    /// Résultats d'une frappe. D'autres réponses peuvent compléter la première, avec
    /// `refined`.
    Results {
        n: u64,
        items: Vec<Item>,
        icons: Vec<Option<Arc<Icon>>>,
        refined: bool,
    },
    /// Icône manquante d'un ou plusieurs résultats de la recherche indiquée.
    Icon(u64, IconKey, Arc<Icon>),
    Failed(String),
    /// Message à montrer, sans erreur.
    Told(&'static str),
    /// Fin d'un minuteur.
    Rang(String),
}

/// Numéro de la dernière frappe : tout travail plus ancien est abandonné.
#[derive(Clone, Default)]
pub struct Latest(Arc<AtomicU64>);

impl Latest {
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn is(&self, n: u64) -> bool {
        self.0.load(Ordering::Relaxed) == n
    }
}

type Answer = Arc<dyn Fn(Reply) + Send + Sync>;

/// Icônes déjà lues. `None` pour celles que Windows n'a pas pu donner.
#[derive(Clone, Default)]
struct Icons(Arc<Mutex<KnownIcons>>);

type KnownIcons = HashMap<IconKey, Option<Arc<Icon>>>;

impl Icons {
    fn lock(&self) -> MutexGuard<'_, KnownIcons> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Travail qui passe par le shell de Windows, parfois lent.
enum Errand {
    Apps,
    Icons(u64, Vec<IconKey>),
}

pub fn start(
    storage: Storage,
    config: Config,
    texts: &'static Texts,
    latest: Latest,
    reply: impl Fn(Reply) + Send + Sync + 'static,
) -> std::io::Result<Sender<Request>> {
    let reply: Answer = Arc::new(reply);
    let names = Names::start(storage.names_index())?;
    let content = storage
        .content_index()
        .map(|index| {
            let data = storage.data().to_owned();
            let sense = Sense::new(storage.sense(), storage.vectors());
            Content::start(data, index, storage.extractor(), sense, (&config).into())
        })
        .transpose()?;
    let (tx, rx) = channel();
    let icons = Icons::default();
    let shell = {
        let (icons, latest) = (icons.clone(), latest.clone());
        let (reply, answers) = (reply.clone(), tx.clone());
        thread("volt-shell", move |errands| {
            let _com = match Com::init() {
                Ok(com) => com,
                Err(e) => return reply(Reply::Failed(e.message())),
            };
            for errand in errands {
                match errand {
                    Errand::Apps => match apps::list() {
                        Ok(list) => {
                            // Une icône absente peut être apparue depuis.
                            icons.lock().retain(|_, icon| icon.is_some());
                            let _ = answers.send(Request::Apps(list));
                        }
                        Err(e) => reply(Reply::Failed(e.message())),
                    },
                    Errand::Icons(n, keys) => {
                        load_icons(&icons, keys, &|| latest.is(n), &|key, icon| {
                            reply(Reply::Icon(n, key, icon))
                        });
                    }
                }
            }
        })?
    };
    let passages = {
        let (content, latest, answers) = (content.clone(), latest.clone(), tx.clone());
        thread("volt-passages", move |queries: Receiver<(u64, String)>| {
            for (n, text) in queries {
                if let Some(content) = content.as_ref().filter(|_| latest.is(n)) {
                    let found = content.search(&text);
                    if !found.is_empty() {
                        let _ = answers.send(Request::Passages(n, found));
                    }
                }
            }
        })?
    };
    let live = {
        let (latest, answers) = (latest.clone(), tx.clone());
        thread("volt-live", move |queries: Receiver<Query>| {
            let mut tools = Tools::new();
            for (n, text, disabled, texts) in queries {
                if latest.is(n) {
                    let found = tools.answer(&text, &disabled, texts);
                    if found.done || !found.first.is_empty() || !found.more.is_empty() {
                        let _ = answers.send(Request::Live(n, found));
                    }
                }
            }
        })?
    };
    let meaning = {
        let (content, latest, answers) = (content.clone(), latest.clone(), tx.clone());
        thread("volt-meaning", move |queries: Receiver<MeaningQuery>| {
            let mut helper = None;
            loop {
                let next = match helper {
                    None => queries.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(_) => queries.recv_timeout(KEEP_SENSE),
                };
                let (mut n, mut text, texts) = match next {
                    Ok(query) => query,
                    Err(RecvTimeoutError::Timeout) => {
                        // Rend la mémoire du modèle.
                        helper = None;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                // Seule la dernière saisie compte, une fois la frappe finie.
                loop {
                    std::thread::sleep(TYPING_PAUSE);
                    match queries.try_iter().last() {
                        Some(newer) => (n, text, _) = newer,
                        None => break,
                    }
                }
                if !latest.is(n) {
                    continue;
                }
                let Some(content) = &content else {
                    let _ = answers.send(Request::Live(n, live::meaning(Meaning::NotReady, texts)));
                    continue;
                };
                if helper.is_none() {
                    helper = content.start_sense();
                }
                let found = helper
                    .as_mut()
                    .map_or(Meaning::Broken, |h| content.meaning(&text, h));
                if matches!(found, Meaning::Broken) {
                    helper = None;
                }
                let _ = answers.send(Request::Live(n, live::meaning(found, texts)));
            }
        })?
    };
    let usage = storage.usage();
    let mut worker = Worker {
        storage,
        config,
        texts,
        latest,
        reply,
        usage,
        names,
        content,
        apps: Vec::new(),
        apps_asked: None,
        icons,
        shell,
        passages,
        live,
        meaning,
        timers: Vec::new(),
        alarms: HashMap::new(),
        next_timer: 0,
        last: Search::default(),
        requests: tx.clone(),
        history: None,
        clipboard: None,
        typing: None,
    };
    std::thread::Builder::new()
        .name("volt-worker".into())
        .spawn(move || {
            worker.refresh_apps();
            if worker.config.clipboard_history {
                worker.follow_clipboard();
            } else if worker.storage.refuses_history() {
                worker.report(worker.storage.delete_history());
            }
            worker.follow_typing();
            for request in rx {
                worker.serve(request);
            }
        })?;
    Ok(tx)
}

/// Fil qui traite, dans l'ordre, ce qu'il reçoit.
fn thread<T: Send + 'static>(
    name: &str,
    run: impl FnOnce(Receiver<T>) + Send + 'static,
) -> std::io::Result<Sender<T>> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || run(rx))?;
    Ok(tx)
}

/// Saisie à soumettre aux extensions, avec celles que l'utilisateur refuse.
type Query = (u64, String, Vec<String>, &'static Texts);

type MeaningQuery = (u64, String, &'static Texts);

struct Worker {
    storage: Storage,
    config: Config,
    texts: &'static Texts,
    latest: Latest,
    reply: Answer,
    usage: Usage,
    names: Names,
    /// Absent si le dossier de Volt ne peut pas être protégé.
    content: Option<Content>,
    apps: Vec<App>,
    apps_asked: Option<Instant>,
    icons: Icons,
    shell: Sender<Errand>,
    passages: Sender<(u64, String)>,
    live: Sender<Query>,
    meaning: Sender<MeaningQuery>,
    timers: Vec<Running>,
    /// Les lâcher arrête le fil du minuteur.
    alarms: HashMap<u64, Sender<()>>,
    next_timer: u64,
    last: Search,
    requests: Sender<Request>,
    /// Historique du presse-papiers et son suivi, absents s'il est désactivé.
    history: Option<History>,
    clipboard: Option<clipboard::Watcher>,
    /// Suivi de la frappe, absent sans raccourci de texte.
    typing: Option<typing::Watcher>,
}

/// Dernière recherche faite, et ce qu'elle a donné.
#[derive(Default)]
struct Search {
    n: u64,
    text: String,
    files: Vec<FileHit>,
    passages: Vec<Passage>,
    live: Live,
    /// Même tirage tant que la saisie ne change pas.
    seed: [u8; 32],
}

impl Worker {
    fn serve(&mut self, request: Request) {
        match request {
            Request::Opened => {
                self.refresh_apps();
                self.forget_old();
            }
            Request::Search(n, text) if self.latest.is(n) => self.search(n, text),
            Request::Search(..) => {}
            Request::Run(Action::ClearHistory) => {
                if self.history.is_some() {
                    self.history = Some(History::default());
                    self.report(self.storage.delete_history());
                }
            }
            Request::Run(Action::ReadImage) => self.read_image(),
            Request::Run(Action::Timer(seconds, label)) => self.start_timer(seconds, label),
            Request::Run(Action::CancelTimer(id)) => {
                self.timers.retain(|t| t.id != id);
                self.alarms.remove(&id);
            }
            Request::Run(action) => self.run(action),
            Request::Configure(config, texts) => self.configure(*config, texts),
            Request::Reread => self.names.reread(),
            Request::Apps(list) => {
                if list != self.apps {
                    self.apps = list;
                    self.refine();
                }
            }
            Request::Passages(n, passages) => {
                if self.last.n == n {
                    self.last.passages = passages;
                    self.refine();
                }
            }
            Request::Live(n, live) => {
                if self.last.n == n {
                    self.last.live = live;
                    self.refine();
                }
            }
            Request::Rang(id) => {
                if let Some(at) = self.timers.iter().position(|t| t.id == id) {
                    let timer = self.timers.remove(at);
                    self.alarms.remove(&id);
                    system::beep();
                    let text = format!("{} {}", self.texts.timer_done, timer.label);
                    (self.reply)(Reply::Rang(text));
                }
            }
            Request::Used(id) => {
                self.usage.record(&id, now());
                // Sans conséquence visible : un message rouvrirait la barre par-dessus
                // l'appli qui vient d'être lancée.
                let _ = self.storage.save_usage(&self.usage);
            }
            Request::Copied(text) => {
                if self.history.as_mut().is_some_and(|h| h.add(&text, now())) {
                    // Un échec ne perd que l'enregistrement. Le signaler ouvrirait la
                    // barre à chaque copie.
                    let _ = self.save_history();
                }
            }
            Request::Quit(done) => drop(done.send(())),
            Request::Forget(text) => {
                if let Some(history) = &mut self.history {
                    history.forget(&text);
                    // Sinon, ce texte reviendrait au prochain lancement.
                    self.report(self.save_history());
                    self.refine();
                }
            }
        }
    }

    /// Chaque minuteur dort sur son propre fil. Il vérifie l'heure chaque minute : le temps
    /// passé en veille compte aussi. Sans minuteur, rien ne se réveille.
    fn start_timer(&mut self, seconds: u32, label: String) {
        let id = self.next_timer;
        self.next_timer += 1;
        let requests = self.requests.clone();
        let (alarm, cancelled) = channel::<()>();
        let due = now() + u64::from(seconds);
        let wait = move || {
            while let Some(left @ 1..) = due.checked_sub(now()) {
                let wait = Duration::from_secs(left.min(60));
                if cancelled.recv_timeout(wait) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
            let _ = requests.send(Request::Rang(id));
        };
        let thread = std::thread::Builder::new().name("volt-timer".into());
        match thread.stack_size(64 << 10).spawn(wait) {
            Ok(_) => {
                self.timers.push(Running { id, label, due });
                self.alarms.insert(id, alarm);
            }
            Err(e) => (self.reply)(Reply::Failed(e.to_string())),
        }
    }

    fn refresh_apps(&mut self) {
        if self.apps_asked.is_none_or(|t| t.elapsed() > APPS_MAX_AGE) {
            self.apps_asked = Some(Instant::now());
            let _ = self.shell.send(Errand::Apps);
        }
    }

    fn configure(&mut self, config: Config, texts: &'static Texts) {
        match &self.content {
            Some(content) if Wanted::from(&config) != Wanted::from(&self.config) => {
                content.set((&config).into());
            }
            None if !config.content_folders.is_empty() => {
                (self.reply)(Reply::Failed(texts.unprotected.into()));
            }
            _ => {}
        }
        let startup = config.start_with_windows != self.config.start_with_windows;
        let saved = self.storage.save_config(&config).map_err(|e| e.to_string());
        let applied = if startup {
            system::set_start_with_windows(config.start_with_windows).map_err(|e| e.message())
        } else {
            Ok(())
        };
        if let Err(why) = saved.and(applied) {
            (self.reply)(Reply::Failed(why));
        }
        if self.config.meaning
            && !config.meaning
            && let Some(Err(e)) = self.content.as_ref().map(Content::forget_meaning)
        {
            (self.reply)(Reply::Failed(format!("{} {e}", texts.meaning_kept)));
        }
        let texts_changed = config.text_shortcuts != self.config.text_shortcuts;
        self.config = config;
        self.texts = texts;
        self.follow_clipboard();
        if texts_changed {
            self.follow_typing();
        }
    }

    fn report(&self, done: std::io::Result<()>) {
        if let Err(e) = done {
            (self.reply)(Reply::Failed(e.to_string()));
        }
    }

    /// Commence ou arrête de retenir ce qui est copié, selon le réglage. Désactiver efface
    /// l'historique.
    fn follow_clipboard(&mut self) {
        if !self.config.clipboard_history {
            // Sur un autre fil : une appli bloquée peut retenir le presse-papiers.
            if let Some(watcher) = self.clipboard.take() {
                std::thread::spawn(move || drop(watcher));
            }
            self.history = None;
            self.report(self.storage.delete_history());
        } else if self.clipboard.is_none() {
            match self.storage.history() {
                Ok(history) => self.history = Some(history),
                Err(e) => return self.report(Err(e)),
            }
            self.forget_old();
            let requests = self.requests.clone();
            let copied = move |text| drop(requests.send(Request::Copied(text)));
            match clipboard::Watcher::start(MAX_TEXT, copied) {
                Ok(watcher) => self.clipboard = Some(watcher),
                Err(e) => (self.reply)(Reply::Failed(e.message())),
            }
        }
    }

    fn follow_typing(&mut self) {
        // L'ancien suivi doit être arrêté avant que le nouveau ne commence.
        self.typing = None;
        let shortcuts = self.config.text_shortcuts.clone();
        if !shortcuts.is_empty() {
            match typing::Watcher::start(shortcuts) {
                Ok(watcher) => self.typing = Some(watcher),
                Err(e) => (self.reply)(Reply::Failed(e.message())),
            }
        }
    }

    fn save_history(&self) -> std::io::Result<()> {
        self.history
            .as_ref()
            .map_or(Ok(()), |history| self.storage.save_history(history))
    }

    fn forget_old(&mut self) {
        if self.history.as_mut().is_some_and(|h| h.trim(now())) {
            let _ = self.save_history();
        }
    }

    fn search(&mut self, n: u64, text: String) {
        let latest = self.latest.clone();
        let Some(files) = self.names.search(&text, FILE_CANDIDATES, &|| !latest.is(n)) else {
            return;
        };
        self.last = Search {
            n,
            text,
            files,
            passages: Vec::new(),
            live: Live::default(),
            seed: seed(),
        };
        self.answer(false);
        let text = &self.last.text;
        if !text.trim().is_empty() {
            let disabled = self.config.disabled_tools.clone();
            if let Some((tool, rest)) = volt_tools::called(text, &disabled)
                && tool.id == "meaning"
                && self.config.meaning
                && rest.chars().count() >= MIN_MEANING
            {
                let _ = self.meaning.send((n, rest.to_owned(), self.texts));
            }
            let _ = self.live.send((n, text.clone(), disabled, self.texts));
        }
        if text.trim().chars().count() >= MIN_CONTENT_QUERY {
            let _ = self.passages.send((n, text.clone()));
        }
    }

    /// Complète la dernière réponse, si c'est encore celle qui est affichée.
    fn refine(&self) {
        if self.latest.is(self.last.n) {
            self.answer(true);
        }
    }

    fn answer(&self, refined: bool) {
        let Search {
            n,
            text,
            files,
            passages,
            live,
            seed,
        } = &self.last;
        let tools = volt_tools::Context {
            lang: self.texts.lang,
            now: jiff::Zoned::now(),
            seed: *seed,
        };
        let items = Sources {
            apps: &self.apps,
            config: &self.config,
            usage: &self.usage,
            files,
            passages,
            history: self.history.as_ref(),
            live,
            timers: &self.timers,
            tools: &tools,
            texts: self.texts,
            now: now(),
        }
        .results(text);
        let mut missing = Vec::new();
        let icons = {
            let known = self.icons.lock();
            items
                .iter()
                .map(|item| {
                    let key = item.icon.as_ref()?;
                    known.get(key).cloned().unwrap_or_else(|| {
                        if !missing.contains(key) {
                            missing.push(key.clone());
                        }
                        None
                    })
                })
                .collect()
        };
        (self.reply)(Reply::Results {
            n: *n,
            items,
            icons,
            refined,
        });
        // Les résultats sont déjà affichés ; les icônes manquantes arrivent ensuite.
        if !missing.is_empty() {
            let _ = self.shell.send(Errand::Icons(*n, missing));
        }
    }

    /// Lit l'image du presse-papiers dans le bac à sable, puis la remplace par son texte.
    fn read_image(&self) {
        let (exe, texts, reply) = (self.storage.extractor(), self.texts, self.reply.clone());
        let work = move || {
            let limits = Limits {
                time: IMAGE_TIME,
                background: false,
                ..Limits::default()
            };
            let read = || -> std::result::Result<_, Failure> {
                let image = match clipboard::image(MAX_DOCUMENT)? {
                    clipboard::Copied::Image(image) => image,
                    clipboard::Copied::TooBig => return Ok(Some(texts.image_too_big)),
                    clipboard::Copied::Other => return Ok(Some(texts.image_missing)),
                };
                let extractor = Extractor::new(&exe, limits)?;
                let text = extractor.extract(Kind::Image, &image.file)?;
                let text = text.unwrap_or_default();
                if text.trim().is_empty() {
                    return Ok(Some(texts.image_empty));
                }
                let text = text.trim_end().replace('\n', "\r\n");
                Ok(clipboard::replace_image(&image, &text)?.then_some(texts.image_read))
            };
            reply(match read() {
                Ok(Some(told)) => Reply::Told(told),
                // L'utilisateur a copié autre chose : il est passé à la suite.
                Ok(None) => return,
                Err(Failure::NoOcr) => Reply::Told(texts.image_no_ocr),
                Err(Failure::TimedOut) => Reply::Told(texts.image_slow),
                Err(Failure::Sandbox(e)) => Reply::Failed(e.message()),
            });
        };
        if let Err(e) = std::thread::Builder::new()
            .name("volt-ocr".into())
            .spawn(work)
        {
            (self.reply)(Reply::Failed(e.to_string()));
        }
    }

    /// Exécute l'action sur son propre fil : une appli lente à démarrer ne retarde
    /// pas la recherche suivante.
    fn run(&self, action: Action) {
        let (reply, requests) = (self.reply.clone(), self.requests.clone());
        let work = move || match Com::init().and_then(|_com| execute(&action)) {
            Ok(()) => {
                if let Some(id) = action.usage_id() {
                    let _ = requests.send(Request::Used(id));
                }
            }
            Err(e) => reply(Reply::Failed(e.message())),
        };
        if let Err(e) = std::thread::Builder::new()
            .name("volt-launch".into())
            .spawn(work)
        {
            (self.reply)(Reply::Failed(e.to_string()));
        }
    }
}

fn load_icons(
    icons: &Icons,
    keys: Vec<IconKey>,
    go_on: &dyn Fn() -> bool,
    found: &dyn Fn(IconKey, Arc<Icon>),
) {
    for key in keys {
        if !go_on() {
            return;
        }
        let known = icons.lock().get(&key).cloned();
        let icon = known.unwrap_or_else(|| {
            let icon = load_icon(&key).ok().map(Arc::new);
            let mut icons = icons.lock();
            if icons.len() >= MAX_ICONS {
                icons.clear();
            }
            icons.insert(key.clone(), icon.clone());
            icon
        });
        if let Some(icon) = icon {
            found(key, icon);
        }
    }
}

fn load_icon(key: &IconKey) -> Result<Icon> {
    match key {
        IconKey::App(app) => apps::icon(app, ICON_SIZE),
        IconKey::Program(path) => icon::of_program(path, ICON_SIZE),
        IconKey::Type(extension) => icon::of_type(extension),
        IconKey::Folder => icon::of_folder(),
        IconKey::Emoji(emoji) => icon::of_emoji(emoji, 56),
        IconKey::Color(color) => {
            const SIDE: u32 = 28;
            let [_, r, g, b] = color.to_be_bytes();
            Ok(Icon {
                size: SIDE,
                rgba: [r, g, b, 255].repeat((SIDE * SIDE) as usize),
            })
        }
    }
}

fn execute(action: &Action) -> Result<()> {
    match action {
        Action::Launch(app) => apps::launch(app),
        Action::Open(path) => shell::open_path(path),
        Action::Reveal(path) => shell::reveal(path),
        Action::OpenUrl(url) => shell::open_url(url),
        Action::Copy(text) => clipboard::copy(text),
        Action::Paste(text) => {
            clipboard::copy(text.as_bytes())?;
            input::paste()
        }
        Action::System(command) => system::run(*command),
        Action::CopySecret(text) => clipboard::copy_secret(text),
        Action::LaunchAsAdmin(app) => apps::launch_as_admin(app),
        Action::OpenAsAdmin(path) => shell::open_path_as_admin(path),
        Action::SettingsPage(target) => shell::open_settings_page(target),
        Action::Switch(window) => {
            tasks::switch_to(Window::from_raw(*window));
            Ok(())
        }
        Action::CloseWindow(window) => tasks::close(Window::from_raw(*window)),
        Action::Stop(program, pids) => tasks::stop(program, pids),
        Action::Volume(level) => sound::set_volume(*level),
        Action::Shell(command) => shell::run_typed_command(command),
        Action::Ssh(host) => shell::open_ssh(host),
        Action::Game(id) => shell::open_steam_game(*id),
        // Traitées par la barre ou par le fil de travail.
        Action::ReadImage
        | Action::Browse
        | Action::ClearHistory
        | Action::Settings
        | Action::Fill(_)
        | Action::Timer(..)
        | Action::CancelTimer(_)
        | Action::Nothing => Ok(()),
    }
}

/// Hasard de Windows. Sans lui, un mot de passe serait devinable : mieux vaut s'arrêter.
fn seed() -> [u8; 32] {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).expect("Windows ne donne plus de hasard");
    seed
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
