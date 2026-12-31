//! Pilote le vrai `volt.exe` : raccourci clavier, frappe, capture, lancement.
#![cfg(windows)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use volt_core::hotkey::Hotkey;
use volt_platform_windows::testing::{self, VK_DOWN, VK_ESCAPE, VK_RETURN};
use volt_platform_windows::window::Window;
use volt_platform_windows::{clipboard, protect};

const HOTKEY: &str = "Ctrl+Alt+Shift+F22";
/// Fond sombre de la barre (#17191e), au format 0xBBGGRR.
const SURFACE: u32 = 0x1E_19_17;
/// Marque ambre de la ligne choisie (#f2b632).
const ACCENT: u32 = 0x32_B6_F2;

struct Volt {
    child: Child,
    dir: PathBuf,
}

impl Volt {
    fn start() -> Self {
        // Pas le dossier temporaire : il est souvent désigné par un nom court (8.3),
        // alors que l'index ne connaît que les noms longs.
        let dir = PathBuf::from(std::env::var_os("PUBLIC").unwrap())
            .join(format!("volt-e2e-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_volt"), dir.join("volt.exe")).unwrap();
        std::fs::write(dir.join("portable.txt"), "").unwrap();
        let extractor = Path::new(env!("CARGO_BIN_EXE_volt")).with_file_name("volt-extract.exe");
        std::fs::copy(extractor, dir.join("volt-extract.exe")).unwrap();
        // Module de la recherche par le sens, absent des essais rapides.
        if let Some(module) = sense() {
            std::fs::create_dir_all(dir.join("sense")).unwrap();
            for file in ["volt-sense.exe", "model.onnx", "tokenizer.json"] {
                std::fs::copy(module.join(file), dir.join("sense").join(file)).unwrap();
            }
        }
        let docs = dir.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(
            docs.join("notes.md"),
            "Le quetzalcoatlus était un ptérosaure géant.",
        )
        .unwrap();
        std::fs::write(
            docs.join("fossile.docx"),
            docx("Un archaeopteryx bien conservé"),
        )
        .unwrap();
        let settings = format!(
            "meaning = {}\nhotkey = '{HOTKEY}'\ntheme = 'dark'\nlanguage = 'fr'\nclipboard_history = true\n\
             content_folders = ['{}']\n\
             [[text_shortcuts]]\nkeyword = 'cdt'\ntext = \"Cordialement,\\nZoé\"",
            sense().is_some(),
            docs.display()
        );
        std::fs::write(dir.join("data/settings.toml"), settings).unwrap();
        let child = Command::new(dir.join("volt.exe")).spawn().unwrap();
        Self { child, dir }
    }
}

fn sense() -> Option<PathBuf> {
    std::env::var_os("VOLT_SENSE").map(PathBuf::from)
}

impl Drop for Volt {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn wait<T>(what: &str, limit: Duration, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = check() {
            return v;
        }
        assert!(
            start.elapsed() < limit,
            "délai dépassé : {what} (premier plan : {:?})",
            testing::foreground_title()
        );
        std::thread::sleep(Duration::from_micros(500));
    }
}

fn save(window: Window, name: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    save_as(window, &dir.join(format!("{name}.png")));
}

fn save_as(window: Window, path: &Path) {
    let shot = window.capture().unwrap();
    let file = std::fs::File::create(path).unwrap();
    let mut png = png::Encoder::new(file, shot.width, shot.height);
    png.set_color(png::ColorType::Rgba);
    png.write_header()
        .unwrap()
        .write_image_data(&shot.rgba)
        .unwrap();
}

const LIMIT: Duration = Duration::from_secs(10);

/// Vrai quand la barre est peinte à l'écran, comme la voit l'utilisateur.
fn is_painted(bar: Window) -> bool {
    bar.is_visible() && bar.pixel_on_screen(300, 50).ok() == Some(SURFACE)
}

/// Attend que la barre soit affichée et prête à recevoir du texte. Le focus seul ne
/// suffit pas : Windows peut encore désigner une fenêtre qui vient d'être cachée.
fn wait_until_open(bar: Window) {
    wait("barre ouverte", LIMIT, || {
        (is_painted(bar) && bar.has_focus()).then_some(())
    });
}

/// Ouvre la barre, saisit `text` et attend un peu les résultats.
fn ask(bar: Window, hotkey: Hotkey, text: &str) {
    if !bar.is_visible() {
        testing::press_hotkey(hotkey).unwrap();
    }
    wait_until_open(bar);
    testing::type_text(text).unwrap();
    std::thread::sleep(Duration::from_millis(700));
}

fn close(bar: Window) {
    testing::press(VK_ESCAPE).unwrap();
    wait("fermeture", LIMIT, || (!bar.is_visible()).then_some(()));
}

fn close_notepad() {
    let _ = Command::new("taskkill")
        .args(["/IM", "notepad.exe", "/F"])
        .output();
}

/// Répète une recherche jusqu'à ce que « copier le chemin » donne `expected` : les
/// index se remplissent en arrière-plan.
fn wait_for_path(bar: Window, hotkey: Hotkey, query: &str, expected: &Path, limit: Duration) {
    let start = Instant::now();
    loop {
        ask(bar, hotkey, query);
        testing::press_hotkey(Hotkey::parse("Ctrl+Shift+C").unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let got = testing::clipboard_text();
        if got.eq_ignore_ascii_case(expected.to_str().unwrap()) {
            println!(
                "« {query} » trouvé après {:.1} s",
                start.elapsed().as_secs_f64()
            );
            return;
        }
        if start.elapsed() >= limit {
            save(bar, "echec");
        }
        if bar.is_visible() {
            close(bar);
        }
        assert!(
            start.elapsed() < limit,
            "« {query} » introuvable, copié : {got:?}\n{}",
            data_files(expected)
        );
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Pour comprendre un échec : fichiers de Volt, avec leur taille et leur âge.
fn data_files(beside: &Path) -> String {
    let mut out = String::new();
    for dir in beside.ancestors().map(|d| d.join("data")) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(meta) = entry.metadata() {
                let age = meta.modified().ok().and_then(|t| t.elapsed().ok());
                let name = entry.file_name();
                out += &format!("{name:?} : {} octets, il y a {age:?}\n", meta.len());
            }
        }
    }
    out
}

fn docx(text: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    write!(zip, "<w:document><w:p><w:t>{text}</w:t></w:p></w:document>").unwrap();
    zip.finish().unwrap().into_inner()
}

/// Un seul test : le clavier et le premier plan sont uniques sur la machine.
#[test]
fn the_real_app_from_end_to_end() {
    let volt = Volt::start();
    let hotkey = Hotkey::parse(HOTKEY).unwrap();

    // Lancé à la main, Volt montre sa barre.
    let bar = wait("première ouverture", Duration::from_secs(30), || {
        testing::find_window("Volt").filter(|w| w.is_visible())
    });
    wait_until_open(bar);
    save(bar, "1-vide");
    testing::type_text("été 12*12").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    save(bar, "2-accents");
    close(bar);

    measure_opening(bar, hotkey, "pendant l'indexation");

    ask(bar, hotkey, "redemarrer");
    testing::press(VK_RETURN).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    save(bar, "3-confirmation");
    assert!(
        bar.is_visible(),
        "redémarrer doit demander une confirmation"
    );
    close(bar);

    ask(bar, hotkey, "notpad");
    save(bar, "4-applis");
    testing::press(VK_RETURN).unwrap();
    wait(
        "Bloc-notes au premier plan",
        Duration::from_secs(20),
        || {
            testing::foreground_title()
                .contains("Notepad")
                .then_some(())
        },
    );
    assert!(!bar.is_visible());
    close_notepad();
    wait("usage enregistré", LIMIT, || {
        std::fs::read_to_string(volt.dir.join("data/usage.toml"))
            .ok()
            .filter(|u| u.contains("app:"))
    });

    // Contenu : texte simple, puis docx lu par le processus isolé.
    let docs = volt.dir.join("docs");
    let limit = Duration::from_secs(120);
    wait_for_path(bar, hotkey, "quetzalcoatlus", &docs.join("notes.md"), limit);
    wait_for_path(
        bar,
        hotkey,
        "archaeopteryx",
        &docs.join("fossile.docx"),
        limit,
    );
    ask(bar, hotkey, "quetzalcoatlus");
    save(bar, "5-contenu");
    close(bar);

    // Images : de vraies captures de la barre, l'une enregistrée, l'autre copiée.
    ask(bar, hotkey, "hippocampe");
    let picture = docs.join("capture.png");
    save_as(bar, &picture);
    close(bar);
    wait_for_path(bar, hotkey, "hippocampe", &picture, limit);
    // Une copie plus récente que l'image n'est jamais remplacée.
    clipboard::copy_image(&bar.capture().unwrap()).unwrap();
    let clipboard::Copied::Image(image) = clipboard::image(64 << 20).unwrap() else {
        panic!("image non trouvée");
    };
    clipboard::copy(b"plus recent").unwrap();
    assert!(!clipboard::replace_image(&image, "ancien").unwrap());
    assert_eq!(testing::clipboard_text(), "plus recent");
    ask(bar, hotkey, "coelacanthe");
    clipboard::copy_image(&bar.capture().unwrap()).unwrap();
    close(bar);
    ask(bar, hotkey, "ocr");
    testing::press(VK_RETURN).unwrap();
    wait("texte de l'image", Duration::from_secs(30), || {
        testing::clipboard_text()
            .contains("coelacanthe")
            .then_some(())
    });
    std::thread::sleep(Duration::from_millis(500));
    save(bar, "10-ocr");
    close(bar);

    // Par le sens : aucun mot de la question n'est dans le document.
    if sense().is_some() {
        let expected = docs.join("notes.md");
        wait("recherche par le sens", Duration::from_secs(180), || {
            ask(bar, hotkey, "sens grand reptile volant de la préhistoire");
            std::thread::sleep(Duration::from_secs(3));
            save(bar, "19-sens");
            testing::press_hotkey(Hotkey::parse("Ctrl+Shift+C").unwrap()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            if bar.is_visible() {
                close(bar);
            }
            testing::clipboard_text()
                .eq_ignore_ascii_case(expected.to_str().unwrap())
                .then_some(())
        });
    }

    // Extensions : celles qui calculent, puis celles qui interrogent Windows.
    for (query, name) in [
        ("?", "11-aide"),
        ("couleur #ff8800", "12-couleur"),
        ("emoji coeur", "13-emoji"),
        ("bluetooth", "14-parametres"),
        ("fen", "15-fenetres"),
        ("tuer", "16-programmes"),
        ("C:\\", "17-dossier"),
        ("ip", "18-ip"),
    ] {
        ask(bar, hotkey, query);
        std::thread::sleep(Duration::from_millis(500));
        save(bar, name);
        close(bar);
    }
    ask(bar, hotkey, "base 255");
    testing::press_hotkey(Hotkey::parse("Ctrl+Shift+C").unwrap()).unwrap();
    testing::press(VK_RETURN).unwrap();
    wait("résultat copié", LIMIT, || {
        (testing::clipboard_text() == "255").then_some(())
    });

    // Noms : disque entier parcouru, puis changements en direct.
    let fresh = volt.dir.join("zorglub-7431.txt");
    std::fs::write(&fresh, "bonjour").unwrap();
    wait_for_path(
        bar,
        hotkey,
        "zorglub-7431",
        &fresh,
        Duration::from_secs(300),
    );
    let renamed = volt.dir.join("zorglonde-7431.txt");
    std::fs::rename(&fresh, &renamed).unwrap();
    wait_for_path(bar, hotkey, "zorglonde", &renamed, Duration::from_secs(5));
    ask(bar, hotkey, "zorglonde");
    save(bar, "6-fichiers");
    testing::press(VK_RETURN).unwrap();
    wait("fichier ouvert", Duration::from_secs(20), || {
        testing::foreground_title()
            .contains("zorglonde")
            .then_some(())
    });
    close_notepad();

    text_shortcut_then_history(bar, hotkey, &volt.dir);

    // Après un défilement, une nouvelle recherche montre de nouveau sa première ligne.
    for n in 10..22 {
        std::fs::write(volt.dir.join(format!("diplodocus-{n}.txt")), "").unwrap();
    }
    std::thread::sleep(Duration::from_secs(3));
    let first_row_is_chosen = || bar.pixel_on_screen(1, 80).unwrap() == ACCENT;
    ask(bar, hotkey, "diplodocu");
    assert!(first_row_is_chosen());
    for _ in 0..9 {
        testing::press(VK_DOWN).unwrap();
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(!first_row_is_chosen(), "la liste doit défiler");
    ask(bar, hotkey, "s");
    save(bar, "8-defilement");
    assert!(
        first_row_is_chosen(),
        "la ligne choisie est hors de l'écran"
    );
    close(bar);

    // Au repos, une fois tous les disques lus. Mesure sans intérêt en débogage. Le délai
    // est celui de `measure.ps1` : il dépend du disque de la machine, pas de Volt.
    if !cfg!(debug_assertions) {
        wait("index des noms", Duration::from_secs(900), || {
            volt.dir.join("data/names.idx").exists().then_some(())
        });
        std::thread::sleep(Duration::from_secs(5));
        measure_opening(bar, hotkey, "au repos");
    }

    // Réglages, ouverts au clavier.
    ask(bar, hotkey, "x");
    testing::press_hotkey(Hotkey::parse("Ctrl+K").unwrap()).unwrap();
    let settings = wait("réglages", LIMIT, || {
        testing::find_window("Volt – Réglages").filter(|w| w.is_visible())
    });
    std::thread::sleep(Duration::from_millis(800));
    save(settings, "7-reglages");
}

/// Dans un vrai Bloc-notes : une abréviation est remplacée, puis un ancien texte copié est
/// collé depuis la barre.
fn text_shortcut_then_history(bar: Window, hotkey: Hotkey, dir: &Path) {
    let note = dir.join("brouillon.txt");
    std::fs::write(&note, "").unwrap();
    let mut notepad = Command::new("notepad.exe").arg(&note).spawn().unwrap();
    let in_front = || {
        testing::foreground_title()
            .contains("brouillon")
            .then_some(())
    };
    wait("brouillon ouvert", Duration::from_secs(20), in_front);
    std::thread::sleep(Duration::from_secs(1));
    let keys = |keys: &str| {
        for key in keys.split(' ') {
            testing::press_hotkey(Hotkey::parse(&format!("Ctrl+{key}")).unwrap()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
        }
    };
    // Vu échouer une fois sur dix-sept, rien n'ayant été copié : en cas d'écart, montre où en
    // était l'écran et ce que donne une seconde copie. L'essai échoue quand même.
    let expect = |expected: &str| {
        keys("A C");
        let written = || testing::clipboard_text().replace("\r\n", "\n");
        let got = written();
        if got == expected {
            return;
        }
        let title = testing::foreground_title();
        save(testing::foreground(), "echec-brouillon");
        std::thread::sleep(Duration::from_secs(1));
        let late = written();
        keys("A C");
        panic!(
            "attendu {expected:?}, copié {got:?}, une seconde après {late:?}, \
             seconde copie {:?}, premier plan {title:?}",
            written()
        );
    };

    // « xcdt » ne change pas : l'abréviation n'y est pas un mot entier.
    testing::press_letters("xcdt cdt ").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    expect("xcdt Cordialement,\nZoé ");

    // Juste après un clic, dans la même fenêtre ; puis avec un signe tapé avec Maj, et une
    // suite tapée sans attendre.
    testing::press(testing::VK_END).unwrap();
    let area = testing::foreground().rect().unwrap();
    testing::click((area.left + area.right) / 2, (area.top + area.bottom) / 2).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    keys("A");
    testing::press_letters("cdt").unwrap();
    testing::press_together(&[testing::VK_SHIFT, testing::VK_1]).unwrap();
    testing::press_letters(" ok").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    expect("Cordialement,\nZoé! ok");

    // Des lettres tapées avant le remplacement commencent un mot : pas d'abréviation au
    // milieu. Maj est tenue, donc Volt attend.
    testing::press(testing::VK_END).unwrap();
    keys("A");
    testing::press_letters("cdt").unwrap();
    testing::press_together(&[testing::VK_SHIFT, testing::VK_1, testing::VK_B]).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    testing::press_letters("cdt ").unwrap();
    std::thread::sleep(Duration::from_secs(1));
    expect("Cordialement,\nZoé!Bcdt ");

    clipboard::copy("Rendez-vous à la gare du Nord".as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    clipboard::copy(b"autre chose").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    ask(bar, hotkey, "pp");
    save(bar, "9-presse-papiers");
    close(bar);
    wait("retour au brouillon", LIMIT, in_front);
    // Le texte sélectionné est remplacé par celui qui est collé.
    ask(bar, hotkey, "pp gare nord");
    testing::press(VK_RETURN).unwrap();
    wait("retour au brouillon", LIMIT, in_front);
    std::thread::sleep(Duration::from_secs(1));
    clipboard::copy(b"rien").unwrap();
    expect("Rendez-vous à la gare du Nord");
    close_notepad();
    let _ = notepad.wait();

    let file = dir.join("data/clipboard.bin");
    let saved = std::fs::read(&file).unwrap();
    assert!(
        !saved.windows(4).any(|w| w == b"gare"),
        "historique en clair"
    );
    let texts = || {
        let plain = protect::unprotect(&std::fs::read(&file).unwrap()).unwrap();
        String::from_utf8(plain).unwrap()
    };
    assert!(texts().contains("gare du Nord"));
    ask(bar, hotkey, "pp gare nord");
    testing::press_together(&[testing::VK_CONTROL, testing::VK_DELETE]).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    close(bar);
    assert!(!texts().contains("gare du Nord") && texts().contains("autre chose"));
    // Vider demande une confirmation, puis efface le fichier.
    ask(bar, hotkey, "pp");
    testing::press(testing::VK_UP).unwrap();
    testing::press(VK_RETURN).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(file.exists() && bar.is_visible());
    testing::press(VK_RETURN).unwrap();
    wait("historique vidé", LIMIT, || (!file.exists()).then_some(()));
}

fn measure_opening(bar: Window, hotkey: Hotkey, when: &str) {
    let mut times = Vec::new();
    // La même mesure depuis la 1.0.1, pour comparer les versions. Comme elle s'enchaîne,
    // chaque appui tombe au même moment du rafraîchissement de l'écran.
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(60));
        let start = Instant::now();
        testing::press_hotkey(hotkey).unwrap();
        // Mesure ce que voit l'utilisateur : la couleur réellement à l'écran.
        wait("barre affichée", LIMIT, || is_painted(bar).then_some(()));
        times.push(start.elapsed());
        wait("focus", LIMIT, || bar.has_focus().then_some(()));
        close(bar);
    }
    report(&format!("raccourci → barre visible, {when}"), times);

    // Avec un appui à n'importe quel moment, et une fois sur deux sans lire l'écran : la
    // lecture attend elle-même l'image suivante, et s'ajoute au résultat.
    let (mut painted, mut shown, mut composed) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..200 {
        std::thread::sleep(Duration::from_micros(60_000 + n * 7_300 % 16_700));
        let start = Instant::now();
        testing::press_hotkey(hotkey).unwrap();
        if n % 2 == 0 {
            wait("barre affichée", LIMIT, || is_painted(bar).then_some(()));
            painted.push(start.elapsed());
        } else {
            wait("barre démasquée", LIMIT, || {
                bar.is_visible().then_some(())
            });
            shown.push(start.elapsed());
            testing::wait_for_frame().unwrap();
            composed.push(start.elapsed());
        }
        wait("focus", LIMIT, || bar.has_focus().then_some(()));
        close(bar);
    }
    report(
        &format!("appui décalé → barre lue à l'écran, {when}"),
        painted,
    );
    report(&format!("appui décalé → fenêtre démasquée, {when}"), shown);
    report(
        &format!("appui décalé → image suivante composée, {when}"),
        composed,
    );

    testing::press_hotkey(hotkey).unwrap();
    wait_until_open(bar);
    std::thread::sleep(Duration::from_millis(500));
    let read = |_| {
        std::thread::sleep(Duration::from_micros(500));
        let start = Instant::now();
        bar.pixel_on_screen(300, 50).unwrap();
        start.elapsed()
    };
    report(
        "lecture d'un pixel, écran immobile",
        (0..100).map(read).collect(),
    );
    close(bar);
}

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    // Rang d'un centile : 95 mesures sur 100 sont inférieures ou égales au p95.
    let ms = |percent: usize| times[(times.len() * percent).div_ceil(100) - 1].as_secs_f64() * 1e3;
    println!(
        "MESURE {what} : p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms ({} mesures)",
        ms(50),
        ms(95),
        ms(100),
        times.len()
    );
}
