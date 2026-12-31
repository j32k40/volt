//! Fil d'interface : affiche la barre et transmet les frappes au fil de travail.

use crate::storage::Storage;
use crate::worker::{self, Latest, Reply, Request};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use volt::confirm::{self, Answer, Pending};
use volt::engine::{Action, BROWSE_QUERY, Item};
use volt_core::commands::SystemCommand;
use volt_core::config::{Config, Language, Theme as ThemeChoice};
use volt_core::hotkey::Hotkey;
use volt_core::lang::{Lang, Texts};
use volt_platform_windows::hotkey::{HotkeyError, HotkeyListener};
use volt_platform_windows::icon::Icon;
use volt_platform_windows::window::{Window, screen_at_cursor};
use volt_platform_windows::{instance, service, system};
use volt_ui::slint::{self, ComponentHandle, Model, VecModel};
use volt_ui::{Bar, ResultItem, Settings, Theme, Tray};

const BAR_WIDTH: f32 = 680.0;
/// Hauteur d'une ligne, et de tout le reste (saisie, message, rappel des touches), comme
/// dans `bar.slint`.
const ROW_HEIGHT: f32 = 48.0;
const AROUND_ROWS: f32 = 56.0 + 32.0 + 28.0 + 9.0;
pub const INSTANCE: &str = "Volt.Instance";
/// Personne ne réagit plus vite à ce qui vient de s'afficher.
const REACTION: Duration = Duration::from_millis(150);

/// Ce qu'une touche fait de la ligne choisie.
#[derive(Clone, Copy)]
enum Key {
    Open,
    Reveal,
    CopyPath,
    Forget,
    Admin,
}

/// Durée d'affichage d'un minuteur auquel personne ne touche.
const UNTOUCHED: Duration = Duration::from_secs(60);
/// Saisies gardées en mémoire pour être rappelées avec la flèche du haut.
const MAX_TYPED: usize = 50;

struct State {
    bar: slint::Weak<Bar>,
    /// La fenêtre existe en permanence, dessinée mais masquée quand la barre est
    /// fermée : l'ouvrir ne demande alors aucun dessin.
    open: Cell<bool>,
    rows: Rc<VecModel<ResultItem>>,
    items: RefCell<Vec<Item>>,
    /// Recherche à laquelle répondent les lignes affichées, et dernière demandée.
    shown: Cell<u64>,
    asked: Cell<u64>,
    /// Heure de la première réponse à la recherche affichée.
    shown_at: Cell<Instant>,
    /// Touche pressée avant l'arrivée des résultats qu'elle vise.
    early: Cell<Option<Key>>,
    /// Un texte de l'historique vient d'être oublié : garder la même position.
    forgetting: Cell<bool>,
    /// Commande en attente d'une seconde validation.
    pending: RefCell<Option<Pending>>,
    /// Saisies validées depuis le lancement, jamais enregistrées, et rang de celle rappelée.
    typed: RefCell<Vec<String>>,
    recalled: Cell<usize>,
    /// Minuteurs arrivés à terme, que l'utilisateur n'a pas encore vus à coup sûr.
    missed: RefCell<Vec<String>>,
    requests: Sender<Request>,
    latest: Latest,
    config: RefCell<Config>,
    /// Programme du service NTFS optionnel.
    service: PathBuf,
    /// Module de la recherche par le sens, installé à part.
    sense: PathBuf,
    texts: Cell<&'static Texts>,
    listener: RefCell<Option<HotkeyListener>>,
    settings: RefCell<Option<Settings>>,
    tray: Tray,
    blur: slint::Timer,
}

pub fn texts_for(config: &Config) -> &'static Texts {
    match config.language {
        Language::Fr => Lang::Fr,
        Language::En => Lang::En,
        Language::System => Lang::from_locale(&system::locale()),
    }
    .texts()
}

thread_local! {
    /// Accès depuis les messages des autres fils, tous exécutés sur ce fil-ci.
    static STATE: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

/// Exécute `f` sur le fil d'interface.
fn on_ui(f: impl FnOnce(&Rc<State>) + Send + 'static) {
    // Échoue seulement quand l'appli se ferme : il n'y a alors rien à afficher.
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(state) = STATE.with_borrow(Option::clone) {
            f(&state);
        }
    });
}

pub fn run(show: bool) -> Result<(), Box<dyn Error>> {
    let first = match instance::acquire(INSTANCE)? {
        instance::Instance::First(first) => first,
        instance::Instance::AlreadyRunning => return Ok(()),
    };
    // Lus une fois avant l'ouverture de toute fenêtre.
    let storage = Storage::open()?;
    let (mut config, dropped) = storage.config();
    // Windows fait foi : l'utilisateur a pu changer ce réglage ailleurs.
    config.start_with_windows = system::starts_with_windows();
    let texts = texts_for(&config);

    let bar = Bar::new()?;
    let rows = Rc::new(VecModel::default());
    bar.set_rows(rows.clone().into());
    let tray = Tray::new()?;

    let (service, sense) = (storage.service(), storage.sense());
    let latest = Latest::default();
    let requests = worker::start(storage, config.clone(), texts, latest.clone(), |reply| {
        on_ui(move |state| state.receive(reply));
    })?;
    let hotkey = Hotkey::parse(&config.hotkey).unwrap_or_default();
    let state = Rc::new(State {
        bar: bar.as_weak(),
        open: Cell::new(false),
        rows,
        items: RefCell::default(),
        shown: Cell::new(0),
        shown_at: Cell::new(Instant::now()),
        asked: Cell::new(0),
        early: Cell::new(None),
        forgetting: Cell::new(false),
        pending: RefCell::default(),
        typed: RefCell::default(),
        recalled: Cell::new(0),
        missed: RefCell::default(),
        requests,
        latest,
        config: RefCell::new(config),
        service,
        sense,
        texts: Cell::new(texts),
        listener: RefCell::default(),
        settings: RefCell::default(),
        tray,
        blur: slint::Timer::default(),
    });
    STATE.set(Some(state.clone()));

    let s = state.clone();
    bar.on_edited(move |text| s.search(&text));
    let s = state.clone();
    bar.on_activated(move |row| s.key(row, Key::Open));
    // Un clic vise la ligne que l'utilisateur voit.
    let s = state.clone();
    bar.on_clicked(move |row| s.act(row, Key::Open));
    let s = state.clone();
    bar.on_dismissed(move || s.hide());

    let s = state.clone();
    bar.on_revealed(move |row| s.key(row, Key::Reveal));
    let s = state.clone();
    bar.on_path_copied(move |row| s.key(row, Key::CopyPath));
    let s = state.clone();
    bar.on_forgotten(move |row| s.key(row, Key::Forget));
    let s = state.clone();
    bar.on_elevated(move |row| s.key(row, Key::Admin));
    let s = state.clone();
    bar.on_recalled(move || s.recall());
    let s = state.clone();
    bar.on_settings_requested(move || s.open_settings());
    // Références faibles : l'icône appartient à `state`, qui ne serait sinon jamais
    // libéré, et elle resterait affichée après la fermeture.
    let s = Rc::downgrade(&state);
    state.tray.on_open(move || {
        if let Some(s) = s.upgrade() {
            s.show();
        }
    });
    let s = Rc::downgrade(&state);
    state.tray.on_settings(move || {
        if let Some(s) = s.upgrade() {
            s.open_settings();
        }
    });
    state.tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    state.set_texts(texts);
    state.tray.show()?;

    first.listen(
        || on_ui(|s| s.show()),
        || {
            on_ui(|_| {
                let _ = slint::quit_event_loop();
            })
        },
    )?;
    let registered = state.register(hotkey);
    on_ui(move |s| {
        s.prepare();
        if show {
            s.show();
        }
        if let Err(why) = registered {
            s.notice(&why);
        } else if dropped {
            s.notice(texts.settings_dropped);
        }
    });
    let shipped = state.service.clone();
    // Un ancien service garde ses anciens défauts : l'utilisateur doit le savoir.
    let check = move || {
        if service::is_outdated(&shipped) {
            on_ui(|s| s.notice(s.texts.get().service_outdated));
        }
    };
    let _ = std::thread::Builder::new()
        .name("volt-version".into())
        .spawn(check);
    slint::run_event_loop_until_quit()?;
    state.latest.next();
    worker::finish(&state.requests);
    // Rompt les références croisées, pour que chaque ressource soit rendue.
    STATE.take();
    state.listener.take();
    Ok(())
}

pub fn native(window: &slint::Window) -> Option<Window> {
    match window.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(Window::from_raw(h.hwnd.get())),
        _ => None,
    }
}

impl State {
    fn set_texts(&self, texts: &'static Texts) {
        self.texts.set(texts);
        if let Some(bar) = self.bar.upgrade() {
            bar.set_placeholder(texts.placeholder.into());
        }
        self.tray.set_open_text(texts.open_bar.into());
        self.tray.set_settings_text(texts.settings.into());
        self.tray.set_quit_text(texts.quit.into());
    }

    /// Remplace le raccourci actif. En cas d'échec, l'ancien est rétabli.
    fn register(&self, hotkey: Hotkey) -> Result<(), String> {
        let texts = self.texts.get();
        let previous = self.listener.take().is_some();
        match HotkeyListener::start(hotkey, || on_ui(|s| s.hotkey())) {
            Ok(listener) => {
                self.listener.replace(Some(listener));
                Ok(())
            }
            Err(e) => {
                if previous && let Some(old) = Hotkey::parse(&self.config.borrow().hotkey) {
                    let old = HotkeyListener::start(old, || on_ui(|s| s.hotkey()));
                    self.listener.replace(old.ok());
                }
                Err(match e {
                    HotkeyError::Taken => format!("{} {hotkey}", texts.hotkey_taken),
                    HotkeyError::Other(e) => format!("{} {}", texts.failed, e.message()),
                })
            }
        }
    }

    fn open_settings(self: &Rc<Self>) {
        self.hide();
        if let Some(ui) = &*self.settings.borrow()
            && ui.window().is_visible()
        {
            // Déjà ouverte : ce qui y est saisi est conservé.
            if let Some(window) = native(ui.window()) {
                window.focus();
            }
            return;
        }
        let state = Rc::downgrade(self);
        let service = self.service.clone();
        let opened = crate::settings::open(
            &self.config.borrow(),
            service::is_installed(),
            self.is_dark(),
            self.sense.clone(),
            self.texts.get(),
            move |config, want| {
                // D'abord ce qui peut échouer : l'accord de Windows n'est demandé qu'une fois.
                state.upgrade().map_or(Ok(()), |s| s.configure(config))?;
                if want != service::is_installed() || want && service::is_outdated(&service) {
                    crate::names::change_service(service.clone(), want, || {
                        on_ui(|s| {
                            let _ = s.requests.send(Request::Reread);
                        })
                    });
                }
                Ok(())
            },
        );
        match opened {
            Ok(ui) => {
                if let Some(window) = native(ui.window()) {
                    window.focus();
                }
                self.settings.replace(Some(ui));
            }
            Err(e) => volt_platform_windows::shell::show_error(&format!("Volt : {e}")),
        }
    }

    fn configure(&self, config: Config) -> Result<(), String> {
        let hotkey = Hotkey::parse(&config.hotkey).unwrap_or_default();
        if config.hotkey != self.config.borrow().hotkey || self.listener.borrow().is_none() {
            self.register(hotkey)?;
        }
        self.set_texts(texts_for(&config));
        let request = Request::Configure(Box::new(config.clone()), self.texts.get());
        let _ = self.requests.send(request);
        self.config.replace(config);
        Ok(())
    }

    /// Touche pressée sur la ligne choisie. Si l'utilisateur tape plus vite que les
    /// résultats n'arrivent, elle attend ceux de sa dernière frappe.
    fn key(self: &Rc<Self>, row: i32, key: Key) {
        if self.shown.get() == self.asked.get() {
            self.act(row, key);
        } else {
            self.early.set(Some(key));
        }
    }

    fn act(self: &Rc<Self>, row: i32, key: Key) {
        let action = match (key, self.action_at(row)) {
            (Key::Open, _) => return self.activate(row),
            (Key::Reveal, Some(Action::Open(path))) => Action::Reveal(path),
            (Key::CopyPath, Some(Action::Open(path))) => Action::Copy(path),
            (Key::CopyPath, Some(Action::Paste(text))) => Action::Copy(text.into_bytes()),
            (Key::Admin, Some(Action::Launch(app))) => Action::LaunchAsAdmin(app),
            (Key::Admin, Some(Action::Open(path))) => Action::OpenAsAdmin(path),
            (Key::Forget, Some(Action::Switch(window))) => Action::CloseWindow(window),
            (Key::Forget, Some(Action::Paste(text))) => {
                self.forgetting.set(true);
                let _ = self.requests.send(Request::Forget(text));
                return;
            }
            _ => return,
        };
        self.hide();
        let _ = self.requests.send(Request::Run(action));
    }

    fn action_at(&self, row: i32) -> Option<Action> {
        let row = usize::try_from(row).ok()?;
        self.items.borrow().get(row).map(|i| i.action.clone())
    }

    /// Un jeu en plein écran peut garder ce raccourci pour lui, si l'utilisateur le veut.
    fn hotkey(self: &Rc<Self>) {
        let quiet = self.config.borrow().quiet_in_full_screen;
        if self.open.get() || !quiet || !system::is_full_screen() {
            self.toggle();
        }
    }

    /// Rappelle la saisie validée juste avant celle affichée.
    fn recall(&self) {
        let typed = self.typed.borrow();
        let back = self.recalled.get() + 1;
        if let Some(text) = typed.len().checked_sub(back).map(|at| typed[at].clone()) {
            drop(typed);
            self.fill(&text);
            self.recalled.set(back);
        }
    }

    fn remember(&self) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        let text = String::from(bar.get_query());
        let mut typed = self.typed.borrow_mut();
        typed.retain(|t| *t != text);
        typed.push(text);
        if typed.len() > MAX_TYPED {
            typed.remove(0);
        }
    }

    fn toggle(self: &Rc<Self>) {
        let focused = self.bar.upgrade().is_some_and(|bar| {
            self.open.get() && native(bar.window()).is_some_and(Window::has_focus)
        });
        if focused { self.hide() } else { self.show() }
    }

    /// Crée la fenêtre et la dessine, hors de l'écran puis masquée.
    fn prepare(&self) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        self.set_theme(&bar);
        bar.window()
            .set_position(slint::PhysicalPosition::new(-32_000, -32_000));
        if let Err(e) = bar.show() {
            return volt_platform_windows::shell::show_error(&format!("Volt : {e}"));
        }
        if let Some(window) = native(bar.window()) {
            let _ = window.style_as_bar();
            window.conceal();
            window.redraw_concealed();
        }
    }

    fn is_dark(&self) -> bool {
        match self.config.borrow().theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => system::prefers_dark(),
        }
    }

    fn set_theme(&self, bar: &Bar) {
        bar.global::<Theme>().set_dark(self.is_dark());
    }

    /// Fin d'un minuteur : l'utilisateur écrit peut-être ailleurs, sa frappe y reste. Le
    /// message est gardé jusqu'à ce qu'il ouvre la barre ou clique dedans.
    fn ring(self: &Rc<Self>, what: String) {
        let focused = self.bar.upgrade().is_some_and(|bar| {
            self.open.get() && native(bar.window()).is_some_and(Window::has_focus)
        });
        if focused {
            return self.notice(&what);
        }
        self.missed.borrow_mut().push(what);
        let quiet = self.config.borrow().quiet_in_full_screen;
        if !quiet || !system::is_full_screen() {
            self.appear(false);
            self.show_missed();
        }
    }

    fn show_missed(self: &Rc<Self>) {
        let missed = self.missed.borrow().join("  ·  ");
        if !missed.is_empty() {
            self.notice(&missed);
        }
    }

    fn show(self: &Rc<Self>) {
        self.appear(true);
        self.show_missed();
        self.missed.borrow_mut().clear();
    }

    /// `focus` : prendre le clavier. Sinon, la barre se referme seule si personne n'y touche.
    fn appear(self: &Rc<Self>, focus: bool) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        self.set_theme(&bar);
        if let Ok(s) = screen_at_cursor() {
            let x = s.x + (s.width - (BAR_WIDTH * s.scale) as i32) / 2;
            let y = s.y + s.height / 5;
            let at = slint::PhysicalPosition::new(x, y);
            // Redonner la même position ferait redessiner toute la barre.
            if bar.window().position() != at {
                bar.window().set_position(at);
            }
            // Sur un petit écran ou à forte échelle, moins de lignes plutôt qu'une barre
            // coupée par le bas.
            let room = (s.y + s.height - y) as f32 / s.scale - AROUND_ROWS;
            bar.set_visible_rows((room / ROW_HEIGHT).floor().clamp(2.0, 8.0) as i32);
        }
        self.open.set(true);
        if let Some(window) = native(bar.window()) {
            if focus {
                window.reveal();
            } else {
                window.reveal_quietly();
            }
        }
        bar.invoke_focus_input();
        let _ = self.requests.send(Request::Opened);
        self.search(&bar.get_query());
        self.hide_when_focus_is_lost((!focus).then_some(UNTOUCHED));
    }

    /// Ce minuteur n'existe que lorsque la barre est visible : aucun réveil au repos.
    fn hide_when_focus_is_lost(self: &Rc<Self>, untouched: Option<Duration>) {
        let start = Instant::now();
        let state = Rc::downgrade(self);
        let mut had_focus = false;
        self.blur.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(100),
            move || {
                let Some(state) = state.upgrade() else { return };
                let Some(bar) = state.bar.upgrade() else {
                    return;
                };
                let focus = native(bar.window()).is_some_and(Window::has_focus);
                let ignored = !had_focus && untouched.is_some_and(|t| start.elapsed() > t);
                if had_focus && !focus || ignored {
                    state.hide();
                }
                if focus && !had_focus {
                    had_focus = true;
                    state.missed.borrow_mut().clear();
                }
            },
        );
    }

    fn hide(&self) {
        if !self.open.replace(false) {
            return;
        }
        self.blur.stop();
        let n = self.latest.next();
        self.asked.set(n);
        self.shown.set(n);
        self.early.take();
        self.recalled.set(0);
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        let window = native(bar.window());
        if let Some(window) = window {
            window.conceal();
        }
        bar.set_query("".into());
        bar.set_notice("".into());
        self.set_items(&bar, Vec::new(), &[], false);
        if let Some(window) = window {
            window.redraw_concealed();
        }
    }

    /// Montre un message, en ouvrant la barre s'il le faut pour qu'il soit vu.
    fn notice(self: &Rc<Self>, text: &str) {
        if !self.open.get() {
            self.show();
        }
        if let Some(bar) = self.bar.upgrade() {
            bar.set_notice(text.into());
        }
    }

    fn search(&self, text: &str) {
        let n = self.latest.next();
        self.asked.set(n);
        self.early.take();
        self.pending.take();
        let _ = self.requests.send(Request::Search(n, text.into()));
    }

    fn receive(self: &Rc<Self>, reply: Reply) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        match reply {
            Reply::Results {
                n,
                items,
                icons,
                refined,
            } if self.latest.is(n) => {
                self.set_items(&bar, items, &icons, refined);
                if !refined {
                    self.shown.set(n);
                    self.shown_at.set(Instant::now());
                }
                if let Some(key) = self.early.take() {
                    self.act(0, key);
                }
            }
            Reply::Icon(n, key, icon) if self.latest.is(n) => {
                let rows: Vec<usize> = {
                    let items = self.items.borrow();
                    let same = items
                        .iter()
                        .enumerate()
                        .filter(|(_, i)| i.icon.as_ref() == Some(&key));
                    same.map(|(row, _)| row).collect()
                };
                for row in rows {
                    self.edit_row(row, |data| {
                        data.icon = image(&icon);
                        data.has_icon = true;
                    });
                }
            }
            Reply::Failed(why) => self.notice(&format!("{} {why}", self.texts.get().failed)),
            Reply::Told(what) => self.notice(what),
            Reply::Rang(what) => self.ring(what),
            Reply::Results { .. } | Reply::Icon(..) => {}
        }
    }

    fn edit_row(&self, row: usize, edit: impl FnOnce(&mut ResultItem)) {
        if let Some(mut data) = self.rows.row_data(row) {
            edit(&mut data);
            self.rows.set_row_data(row, data);
        }
    }

    /// `refined` complète la même recherche : la ligne choisie le reste, même si sa
    /// position change, ainsi que la demande de confirmation. Mais juste après la
    /// première réponse, personne n'a encore pu choisir : la première ligne le reste,
    /// et un document trouvé passe devant la recherche web.
    fn set_items(&self, bar: &Bar, items: Vec<Item>, icons: &[Option<Arc<Icon>>], refined: bool) {
        let rows: Vec<ResultItem> = items
            .iter()
            .enumerate()
            .map(|(n, i)| {
                let icon = icons.get(n).and_then(Option::as_ref);
                ResultItem {
                    title: i.title.as_str().into(),
                    subtitle: i.subtitle.as_str().into(),
                    tag: i.tag.into(),
                    has_icon: icon.is_some(),
                    icon: icon.map_or_else(slint::Image::default, |i| image(i)),
                    hints: i.hints.into(),
                }
            })
            .collect();
        let same = |item: &Item| {
            let chosen = usize::try_from(bar.get_current()).ok()?;
            let old = self.items.borrow();
            let old = old.get(chosen)?;
            Some(old.action == item.action && old.tag == item.tag)
        };
        let too_soon = bar.get_current() == 0
            && self.pending.borrow().is_none()
            && self.shown_at.get().elapsed() < REACTION;
        let mut current = (refined && !too_soon)
            .then(|| items.iter().position(|i| same(i) == Some(true)))
            .flatten();
        if self.forgetting.take() && refined && current.is_none() {
            // La ligne suivante a pris la place du texte oublié.
            let row = usize::try_from(bar.get_current()).unwrap_or(0);
            current = Some(row.min(items.len().saturating_sub(1)));
        }
        self.rows.set_vec(rows);
        self.items.replace(items);
        bar.set_current(current.unwrap_or(0) as i32);
        bar.invoke_show_current();
        let pending = self.pending.take().filter(|_| refined);
        if let Some(pending) = pending {
            self.ask_to_confirm(pending);
        }
    }

    /// Remplace la saisie, que l'utilisateur peut continuer.
    fn fill(&self, text: &str) {
        if let Some(bar) = self.bar.upgrade() {
            bar.set_query(text.into());
            bar.invoke_cursor_to_end();
            self.search(text);
        }
    }

    /// Demande une seconde validation, sur la ligne de cette commande.
    fn ask_to_confirm(&self, pending: Pending) {
        let row = self
            .items
            .borrow()
            .iter()
            .position(|i| i.action == pending.action);
        if let Some(row) = row {
            let texts = self.texts.get();
            let hint = match pending.action {
                Action::ClearHistory => texts.clear_hint,
                Action::System(SystemCommand::EmptyTrash) => texts.trash_hint,
                _ => texts.confirm_hint,
            };
            self.edit_row(row, |data| {
                data.subtitle = hint.into();
                data.tag = texts.confirm.into();
            });
            self.pending.replace(Some(pending));
        }
    }

    fn activate(self: &Rc<Self>, row: i32) {
        let Some(action) = self.action_at(row) else {
            return;
        };
        match action {
            Action::Nothing => return,
            Action::Settings => return self.open_settings(),
            // La suite de la saisie cherche dans l'historique.
            Action::Browse => return self.fill(BROWSE_QUERY),
            Action::Fill(text) => return self.fill(&text),
            _ => {}
        }
        if action.needs_confirmation() {
            let now = Instant::now();
            let answer = confirm::answer(self.pending.borrow().as_ref(), &action, now);
            match answer {
                Answer::Ask => return self.ask_to_confirm(Pending::new(action, now)),
                Answer::Ignore => return,
                Answer::Confirmed => {}
            }
        }
        self.remember();
        // Fermer d'abord : l'appli lancée peut ainsi prendre le focus.
        self.hide();
        let _ = self.requests.send(Request::Run(action));
    }
}

fn image(icon: &Icon) -> slint::Image {
    let pixels = slint::SharedPixelBuffer::clone_from_slice(&icon.rgba, icon.size, icon.size);
    slint::Image::from_rgba8_premultiplied(pixels)
}
