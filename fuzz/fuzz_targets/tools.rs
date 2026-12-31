//! Saisies données aux extensions, et fichiers d'autres programmes qu'elles lisent.
#![no_main]

use libfuzzer_sys::fuzz_target;
use volt_core::lang::Lang;
use volt_tools::{Context, TOOLS, bookmarks, called, recognized, settings};

fuzz_target!(|data: &[u8]| {
    bookmarks::chromium(data);
    bookmarks::firefox(data);
    let mut packed = b"mozLz40\0".to_vec();
    packed.extend(data);
    bookmarks::firefox(&packed);
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    bookmarks::steam_values(text, "name");
    for host in bookmarks::ssh_hosts(text) {
        assert!(bookmarks::is_host(&host));
    }
    volt_core::web::as_address(text);
    volt_core::web::match_built_in(text);
    let text: String = text.chars().take(200).collect();
    let context = Context {
        lang: if data.len() % 2 == 0 { Lang::Fr } else { Lang::En },
        now: jiff::Zoned::default(),
        seed: [3; 32],
    };
    called(&text, &[]);
    recognized(&text, &context, &[]);
    settings::search(&text, context.lang, 5);
    let tool = data.first().map_or(0, |b| usize::from(*b)) % TOOLS.len();
    TOOLS[tool].run(&text, &context);
});
