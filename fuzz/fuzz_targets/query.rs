//! Tout ce qui lit le texte tapé dans la barre ou les réglages.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_core::{calc, config::Config, hotkey::Hotkey, lang::Lang, text, units, web};

fuzz_target!(|data: &str| {
    for lang in [Lang::Fr, Lang::En] {
        if let Some(v) = calc::eval(data, lang) {
            calc::format(v);
        }
        units::convert(data, lang);
    }
    text::fold(data);
    if let Some(h) = Hotkey::parse(data) {
        assert_eq!(Hotkey::parse(&h.to_string()), Some(h));
    }
    if let Ok((config, _)) = Config::from_toml(data) {
        assert!(web::is_valid_template(&config.search_engine));
    }
    let (template, query) = data.split_once('\n').unwrap_or(("https://a.fr/?q={q}", data));
    if web::is_valid_template(template)
        && let Some(url) = web::build_url(template, query)
    {
        assert!(url.starts_with("https://") || url.starts_with("http://"));
        // La recherche ne peut pas changer le site ouvert.
        // Pour un navigateur, l'hôte s'arrête au premier de ces caractères.
        let host = |u: &str| {
            let rest = u.split_once("://").map(|(_, rest)| rest.to_owned())?;
            rest.split(['/', '?', '#', '\\']).next().map(str::to_owned)
        };
        assert_eq!(host(&url), host(template));
        assert!(!url.chars().any(|c| c.is_control() || c == '"'));
    }
});
