//! Fenêtre de réglages : remplissage, vérification et enregistrement.

use crate::bar::native;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use volt_core::config::{Config, Language, Theme};
use volt_core::hotkey::Hotkey;
use volt_core::lang::Texts;
use volt_core::snippets::TextShortcut;
use volt_core::web::{WebShortcut, is_valid_template};
use volt_platform_windows::dialog;
use volt_ui::slint::{ComponentHandle, Model, PlatformError, SharedString, VecModel};
use volt_ui::{Settings, SettingsTexts};

const THEMES: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
const LANGUAGES: [Language; 3] = [Language::System, Language::Fr, Language::En];

/// `fast` indique si le service NTFS est installé, et `sense` est le programme de la recherche
/// par le sens, qui peut manquer. `save` reçoit des réglages déjà
/// vérifiés et l'état voulu du service, et peut renvoyer un message d'erreur.
pub fn open(
    config: &Config,
    fast: bool,
    dark: bool,
    sense: PathBuf,
    t: &'static Texts,
    save: impl Fn(Config, bool) -> Result<(), String> + 'static,
) -> Result<Settings, PlatformError> {
    let ui = Settings::new()?;
    ui.set_t(texts(t));
    // Sur un autre fil : celui de l'interface n'attend jamais un disque.
    let missing = Arc::new(AtomicBool::new(false));
    let found = missing.clone();
    let look = move || found.store(!sense.is_file(), Ordering::Relaxed);
    let _ = std::thread::Builder::new()
        .name("volt-look".into())
        .spawn(look);
    ui.invoke_use_theme(dark);
    ui.set_hotkey(config.hotkey.as_str().into());
    ui.set_theme(position(&THEMES, &config.theme));
    ui.set_language(position(&LANGUAGES, &config.language));
    ui.set_startup(config.start_with_windows);
    ui.set_fast(fast);
    ui.set_engine(config.search_engine.as_str().into());
    let lines: Vec<String> = config
        .web_shortcuts
        .iter()
        .map(|s| format!("{}, {}, {}", s.keyword, s.name, s.url))
        .collect();
    ui.set_shortcuts(lines.join("\n").into());
    let lines: Vec<String> = config
        .text_shortcuts
        .iter()
        .map(TextShortcut::to_line)
        .collect();
    ui.set_texts(lines.join("\n").into());
    ui.set_clipboard(config.clipboard_history);
    ui.set_images(config.read_images);
    ui.set_quiet(config.quiet_in_full_screen);
    ui.set_meaning(config.meaning);
    ui.set_tools(config.disabled_tools.join(", ").into());
    let folders: Rc<VecModel<SharedString>> = Rc::new(
        config
            .content_folders
            .iter()
            .map(SharedString::from)
            .collect::<Vec<_>>()
            .into(),
    );
    ui.set_folders(folders.clone().into());

    let weak = ui.as_weak();
    ui.on_add_folder(move || {
        let Some(owner) = weak.upgrade().and_then(|ui| native(ui.window())) else {
            return;
        };
        let weak = weak.clone();
        // Sur un autre fil : la barre et le raccourci répondent pendant le choix.
        let choose = move || {
            let chosen = dialog::pick_folder(owner);
            let _ = weak.upgrade_in_event_loop(move |ui| add_folder(&ui, chosen));
        };
        let _ = std::thread::Builder::new()
            .name("volt-dialog".into())
            .spawn(choose);
    });
    let list = folders.clone();
    ui.on_remove_folder(move |row| {
        if let Ok(row) = usize::try_from(row)
            && row < list.row_count()
        {
            list.remove(row);
        }
    });
    let weak = ui.as_weak();
    ui.on_cancelled(move || {
        if let Some(ui) = weak.upgrade() {
            let _ = ui.hide();
        }
    });
    let weak = ui.as_weak();
    ui.on_saved(move || {
        let Some(ui) = weak.upgrade() else { return };
        let checked =
            read(&ui, t).and_then(|c| match c.meaning && missing.load(Ordering::Relaxed) {
                true => Err(t.set_meaning_missing.into()),
                false => Ok(c),
            });
        match checked.and_then(|c| save(c, ui.get_fast())) {
            Ok(()) => {
                let _ = ui.hide();
            }
            Err(why) => ui.set_error(why.into()),
        }
    });
    ui.show()?;
    Ok(ui)
}

fn add_folder(ui: &Settings, chosen: volt_platform_windows::Result<Option<String>>) {
    match chosen {
        Ok(Some(folder)) => {
            let folders = ui.get_folders();
            let list = folders
                .as_any()
                .downcast_ref::<VecModel<SharedString>>()
                .filter(|list| list.iter().all(|f| f != folder.as_str()));
            if let Some(list) = list {
                list.push(folder.into());
            }
        }
        Ok(None) => {}
        Err(e) => ui.set_error(e.message().into()),
    }
}

fn position<T: PartialEq>(all: &[T], value: &T) -> i32 {
    all.iter().position(|v| v == value).map_or(0, |i| i as i32)
}

fn choice<T: Copy>(all: &[T], index: i32) -> T {
    all[usize::try_from(index).unwrap_or(0).min(all.len() - 1)]
}

fn read(ui: &Settings, t: &Texts) -> Result<Config, String> {
    let hotkey = Hotkey::parse(&ui.get_hotkey()).ok_or(t.set_hotkey_bad)?;
    let engine = ui.get_engine().trim().to_owned();
    if !is_valid_template(&engine) {
        return Err(t.set_engine_bad.into());
    }
    Ok(Config {
        hotkey: hotkey.to_string(),
        theme: choice(&THEMES, ui.get_theme()),
        language: choice(&LANGUAGES, ui.get_language()),
        start_with_windows: ui.get_startup(),
        search_engine: engine,
        web_shortcuts: shortcuts(&ui.get_shortcuts(), t)?,
        text_shortcuts: text_shortcuts(&ui.get_texts(), t)?,
        clipboard_history: ui.get_clipboard(),
        read_images: ui.get_images(),
        quiet_in_full_screen: ui.get_quiet(),
        meaning: ui.get_meaning(),
        disabled_tools: disabled_tools(&ui.get_tools(), t)?,
        content_folders: ui.get_folders().iter().map(String::from).collect(),
    })
}

fn disabled_tools(text: &str, t: &Texts) -> Result<Vec<String>, String> {
    let ids = text.split(',').map(str::trim).filter(|id| !id.is_empty());
    ids.map(|id| {
        let known = volt_tools::TOOLS
            .iter()
            .find(|tool| tool.id.eq_ignore_ascii_case(id));
        known
            .map(|tool| tool.id.to_owned())
            .ok_or_else(|| format!("{} {id}", t.set_tools_bad))
    })
    .collect()
}

fn shortcuts(text: &str, t: &Texts) -> Result<Vec<WebShortcut>, String> {
    let mut out: Vec<WebShortcut> = Vec::new();
    for (n, line) in text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        // L'adresse peut contenir des virgules : seules les deux premières séparent.
        let mut parts = line.splitn(3, ',').map(str::trim);
        let shortcut = match (parts.next(), parts.next(), parts.next()) {
            (Some(k), Some(name), Some(url)) => WebShortcut::new(k, name, url),
            _ => WebShortcut::new("", "", ""),
        };
        if !shortcut.is_valid() || out.iter().any(|s| s.keyword == shortcut.keyword) {
            return Err(format!("{} {}", t.set_shortcuts_bad, n + 1));
        }
        out.push(shortcut);
    }
    Ok(out)
}

fn text_shortcuts(text: &str, t: &Texts) -> Result<Vec<TextShortcut>, String> {
    let mut out: Vec<TextShortcut> = Vec::new();
    let lines = text.lines().enumerate();
    for (n, line) in lines.filter(|(_, l)| !l.trim().is_empty()) {
        let shortcut = TextShortcut::from_line(line)
            .filter(|new| out.iter().all(|s| s.keyword != new.keyword))
            .ok_or_else(|| format!("{} {}", t.set_texts_bad, n + 1))?;
        out.push(shortcut);
    }
    Ok(out)
}

fn texts(t: &Texts) -> SettingsTexts {
    SettingsTexts {
        title: t.settings.into(),
        hotkey: t.set_hotkey.into(),
        hotkey_help: t.set_hotkey_help.into(),
        theme: t.set_theme.into(),
        language: t.set_language.into(),
        system: t.choice_system.into(),
        light: t.theme_light.into(),
        dark: t.theme_dark.into(),
        startup: t.set_startup.into(),
        fast: t.set_fast.into(),
        fast_help: t.set_fast_help.into(),
        engine: t.set_engine.into(),
        engine_help: t.set_engine_help.into(),
        shortcuts: t.set_shortcuts.into(),
        shortcuts_help: t.set_shortcuts_help.into(),
        texts: t.set_texts.into(),
        texts_help: t.set_texts_help.into(),
        clipboard: t.set_clipboard.into(),
        clipboard_help: t.set_clipboard_help.into(),
        images: t.set_images.into(),
        images_help: t.set_images_help.into(),
        tools: t.set_tools.into(),
        tools_help: t.set_tools_help.into(),
        quiet: t.set_quiet.into(),
        meaning: t.set_meaning.into(),
        meaning_help: t.set_meaning_help.into(),
        folders: t.set_folders.into(),
        folders_help: t.set_folders_help.into(),
        add: t.add_folder.into(),
        remove: t.remove_folder.into(),
        save: t.save.into(),
        cancel: t.cancel.into(),
    }
}
