//! Fil d'interface : affiche la barre et transmet les frappes au fil de travail.

use crate::storage::Storage;
use crate::worker::{self, Latest, Reply, Request};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::Duration;
use volt::engine::{Action, Item};
use volt_core::config::{Config, Language, Theme as ThemeChoice};
use volt_core::hotkey::Hotkey;
use volt_core::lang::{Lang, Texts};
use volt_platform_windows::hotkey::{HotkeyError, HotkeyListener};
use volt_platform_windows::window::{Window, screen_at_cursor};
use volt_platform_windows::{instance, system};
use volt_ui::slint::{self, ComponentHandle, Model, VecModel};
use volt_ui::{Bar, ResultItem, Theme};

const BAR_WIDTH: f32 = 680.0;

struct State {
    bar: slint::Weak<Bar>,
    rows: Rc<VecModel<ResultItem>>,
    items: RefCell<Vec<Item>>,
    /// Commande en attente d'une seconde validation.
    pending: RefCell<Option<Action>>,
    requests: Sender<Request>,
    latest: Latest,
    config: Config,
    texts: &'static Texts,
    blur: slint::Timer,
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

pub fn run() -> Result<(), Box<dyn Error>> {
    let first = match instance::acquire("Volt.Instance")? {
        instance::Instance::First(first) => first,
        instance::Instance::AlreadyRunning => return Ok(()),
    };
    // Lus une fois avant l'ouverture de toute fenêtre.
    let storage = Storage::open()?;
    let config = storage.config();
    let lang = match config.language {
        Language::Fr => Lang::Fr,
        Language::En => Lang::En,
        Language::System => Lang::from_locale(&system::locale()),
    };
    let texts = lang.texts();

    let bar = Bar::new()?;
    let rows = Rc::new(VecModel::default());
    bar.set_rows(rows.clone().into());
    bar.set_placeholder(texts.placeholder.into());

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
        config,
        texts,
        blur: slint::Timer::default(),
    });
    STATE.set(Some(state.clone()));

    let s = state.clone();
    bar.on_edited(move |text| s.search(&text));
    let s = state.clone();
    bar.on_activated(move |row| s.activate(row));
    let s = state.clone();
    bar.on_dismissed(move || s.hide());

    first.on_relaunch(|| on_ui(|s| s.show()))?;
    let listener = HotkeyListener::start(hotkey, || on_ui(|s| s.toggle()));
    if let Err(e) = &listener {
        let detail = match e {
            HotkeyError::Taken => format!("{} {hotkey}", texts.hotkey_taken),
            HotkeyError::Other(e) => format!("{} {}", texts.failed, e.message()),
        };
        // Sans raccourci, la barre doit s'ouvrir pour que le message soit vu.
        on_ui(move |s| {
            s.show();
            s.notice(&detail);
        });
    }
    slint::run_event_loop_until_quit()?;
    drop(listener);
    Ok(())
}

impl State {
    fn window(&self, bar: &Bar) -> Option<Window> {
        let handle = bar.window().window_handle();
        match handle.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(Window::from_raw(h.hwnd.get())),
            _ => None,
        }
    }

    fn toggle(self: &Rc<Self>) {
        let focused = self.bar.upgrade().is_some_and(|bar| {
            self.window(&bar)
                .is_some_and(|w| w.is_visible() && w.has_focus())
        });
        if focused { self.hide() } else { self.show() }
    }

    fn show(self: &Rc<Self>) {
        let Some(bar) = self.bar.upgrade() else {
            return;
        };
        let dark = match self.config.theme {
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
        if let Some(window) = self.window(&bar) {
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
                let focus = state.window(&bar).is_some_and(Window::has_focus);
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
            self.set_items(&bar, Vec::new());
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
            Reply::Results(n, items) if self.latest.is(n) => self.set_items(&bar, items),
            Reply::Icon(n, row, icon) if self.latest.is(n) => {
                if let Some(mut data) = self.rows.row_data(row) {
                    let pixels = slint::SharedPixelBuffer::clone_from_slice(
                        &icon.rgba, icon.size, icon.size,
                    );
                    data.icon = slint::Image::from_rgba8_premultiplied(pixels);
                    data.has_icon = true;
                    self.rows.set_row_data(row, data);
                }
            }
            Reply::Failed(why) => self.notice(&format!("{} {why}", self.texts.failed)),
            Reply::Results(..) | Reply::Icon(..) => {}
        }
    }

    fn set_items(&self, bar: &Bar, items: Vec<Item>) {
        let rows: Vec<ResultItem> = items
            .iter()
            .map(|i| ResultItem {
                title: i.title.as_str().into(),
                subtitle: i.subtitle.as_str().into(),
                tag: i.tag.into(),
                icon: slint::Image::default(),
                has_icon: false,
            })
            .collect();
        bar.set_current(0);
        self.rows.set_vec(rows);
        self.items.replace(items);
    }

    fn activate(&self, row: i32) {
        let action = usize::try_from(row)
            .ok()
            .and_then(|r| self.items.borrow().get(r).map(|i| i.action.clone()));
        let Some(action) = action else { return };
        if let Action::System(command) = action
            && command.needs_confirmation()
            && self.pending.borrow().as_ref() != Some(&action)
        {
            self.pending.replace(Some(action));
            if let Some(mut data) = self.rows.row_data(row as usize) {
                data.subtitle = self.texts.confirm_hint.into();
                data.tag = self.texts.confirm.into();
                self.rows.set_row_data(row as usize, data);
            }
            return;
        }
        // Fermer d'abord : l'appli lancée peut ainsi prendre le focus.
        self.hide();
        let _ = self.requests.send(Request::Run(action));
    }
}
