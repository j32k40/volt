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
use std::time::Duration;
use volt::engine::{Action, Item};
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
pub const INSTANCE: &str = "Volt.Instance";

struct State {
    bar: slint::Weak<Bar>,
    rows: Rc<VecModel<ResultItem>>,
    items: RefCell<Vec<Item>>,
    /// Commande en attente d'une seconde validation.
    pending: RefCell<Option<Action>>,
    requests: Sender<Request>,
    latest: Latest,
    config: RefCell<Config>,
    /// Programme du service NTFS optionnel.
    service: PathBuf,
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
    let config = storage.config();
    let texts = texts_for(&config);

    let bar = Bar::new()?;
    let rows = Rc::new(VecModel::default());
    bar.set_rows(rows.clone().into());
    let tray = Tray::new()?;

    let service = storage.service();
    let latest = Latest::default();
    let requests = worker::start(storage, config.clone(), texts, latest.clone(), |reply| {
        on_ui(move |state| state.receive(reply));
    })?;
    let hotkey = Hotkey::parse(&config.hotkey).unwrap_or_default();
    let state = Rc::new(State {
        bar: bar.as_weak(),
        rows,
        items: RefCell::default(),
        pending: RefCell::default(),
        requests,
        latest,
        config: RefCell::new(config),
        service,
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
    bar.on_activated(move |row| s.activate(row));
    let s = state.clone();
    bar.on_dismissed(move || s.hide());

    let s = state.clone();
    bar.on_revealed(move |row| s.with_file(row, Action::Reveal));
    let s = state.clone();
    bar.on_path_copied(move |row| s.with_file(row, Action::Copy));
    let s = state.clone();
    bar.on_settings_requested(move || s.open_settings());
    let s = state.clone();
    state.tray.on_open(move || s.show());
    let s = state.clone();
    state.tray.on_settings(move || s.open_settings());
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
    if show || registered.is_err() {
        on_ui(move |s| {
            s.show();
            // Sans raccourci, la barre s'ouvre pour que le message soit vu.
            if let Err(why) = registered {
                s.notice(&why);
            }
        });
    }
    slint::run_event_loop_until_quit()?;
    // Rompt les références croisées, pour que chaque ressource soit rendue.
    STATE.take();
    state.listener.take();
    Ok(())
}

fn native(window: &slint::Window) -> Option<Window> {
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
            bar.set_hints(texts.hints.into());
        }
        self.tray.set_open_text(texts.open_bar.into());
        self.tray.set_settings_text(texts.settings.into());
        self.tray.set_quit_text(texts.quit.into());
    }

    /// Remplace le raccourci actif. En cas d'échec, l'ancien est rétabli.
    fn register(&self, hotkey: Hotkey) -> Result<(), String> {
        let texts = self.texts.get();
        let previous = self.listener.take().is_some();
        match HotkeyListener::start(hotkey, || on_ui(|s| s.toggle())) {
            Ok(listener) => {
                self.listener.replace(Some(listener));
                Ok(())
            }
            Err(e) => {
                if previous && let Some(old) = Hotkey::parse(&self.config.borrow().hotkey) {
                    let old = HotkeyListener::start(old, || on_ui(|s| s.toggle()));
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
        let (fast, service) = (service::is_installed(), self.service.clone());
        let opened = crate::settings::open(
            &self.config.borrow(),
            fast,
            self.texts.get(),
            move |config, want| {
                if want != fast {
                    crate::names::change_service(service.clone(), want);
                }
                state.upgrade().map_or(Ok(()), |s| s.configure(config))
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

    /// Lance `action` sur le fichier de cette ligne, si c'en est un.
    fn with_file(&self, row: i32, action: fn(Vec<u8>) -> Action) {
        if let Some(Action::Open(path)) = self.action_at(row) {
            self.hide();
            let _ = self.requests.send(Request::Run(action(path)));
        }
    }

    fn action_at(&self, row: i32) -> Option<Action> {
        let row = usize::try_from(row).ok()?;
        self.items.borrow().get(row).map(|i| i.action.clone())
    }

    fn toggle(self: &Rc<Self>) {
        let focused = self.bar.upgrade().is_some_and(|bar| {
            native(bar.window()).is_some_and(|w| w.is_visible() && w.has_focus())
        });
        if focused { self.hide() } else { self.show() }
    }

    fn show(self: &Rc<Self>) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        let dark = match self.config.borrow().theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => system::prefers_dark(),
        };
        bar.global::<Theme>().set_dark(dark);
        bar.set_notice("".into());
        if let Ok(s) = screen_at_cursor() {
            let x = s.x + (s.width - (BAR_WIDTH * s.scale) as i32) / 2;
            let y = s.y + s.height / 5;
            bar.window()
                .set_position(slint::PhysicalPosition::new(x, y));
        }
        if let Err(e) = bar.show() {
            return volt_platform_windows::shell::show_error(&format!("Volt : {e}"));
        }
        if let Some(window) = native(bar.window()) {
            let _ = window.style_as_bar();
            window.focus();
        }
        bar.invoke_focus_input();
        let _ = self.requests.send(Request::Opened);
        self.search(&bar.get_query());
        self.hide_when_focus_is_lost();
    }

    /// Ce minuteur n'existe que lorsque la barre est visible : aucun réveil au repos.
    fn hide_when_focus_is_lost(self: &Rc<Self>) {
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
                if had_focus && !focus {
                    state.hide();
                }
                had_focus |= focus;
            },
        );
    }

    fn hide(&self) {
        self.blur.stop();
        self.latest.next();
        self.pending.take();
        if let Some(bar) = self.bar.upgrade() {
            bar.set_query("".into());
            self.set_items(&bar, Vec::new(), &[], false);
            let _ = bar.hide();
        }
    }

    fn notice(&self, text: &str) {
        if let Some(bar) = self.bar.upgrade() {
            bar.set_notice(text.into());
        }
    }

    fn search(&self, text: &str) {
        self.pending.take();
        let _ = self
            .requests
            .send(Request::Search(self.latest.next(), text.into()));
    }

    fn receive(&self, reply: Reply) {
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
            }
            Reply::Icon(n, row, icon) if self.latest.is(n) => {
                if let Some(mut data) = self.rows.row_data(row) {
                    data.icon = image(&icon);
                    data.has_icon = true;
                    self.rows.set_row_data(row, data);
                }
            }
            Reply::Failed(why) => self.notice(&format!("{} {why}", self.texts.get().failed)),
            Reply::Results { .. } | Reply::Icon(..) => {}
        }
    }

    /// `refined` complète la même recherche : la ligne choisie est conservée.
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
                    is_file: matches!(i.action, Action::Open(_)),
                }
            })
            .collect();
        if !refined {
            bar.set_current(0);
            // Une commande en attente de confirmation ne survit pas à une autre liste.
            self.pending.take();
        }
        self.rows.set_vec(rows);
        self.items.replace(items);
    }

    fn activate(&self, row: i32) {
        let Some(action) = self.action_at(row) else {
            return;
        };
        if let Action::System(command) = action
            && command.needs_confirmation()
            && self.pending.borrow().as_ref() != Some(&action)
        {
            self.pending.replace(Some(action));
            if let Some(mut data) = self.rows.row_data(row as usize) {
                data.subtitle = self.texts.get().confirm_hint.into();
                data.tag = self.texts.get().confirm.into();
                self.rows.set_row_data(row as usize, data);
            }
            return;
        }
        // Fermer d'abord : l'appli lancée peut ainsi prendre le focus.
        self.hide();
        let _ = self.requests.send(Request::Run(action));
    }
}

fn image(icon: &Icon) -> slint::Image {
    let pixels = slint::SharedPixelBuffer::clone_from_slice(&icon.rgba, icon.size, icon.size);
    slint::Image::from_rgba8_premultiplied(pixels)
}
