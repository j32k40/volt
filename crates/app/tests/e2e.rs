//! Pilote le vrai `volt.exe` : raccourci clavier, frappe, capture, lancement.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use volt_core::hotkey::Hotkey;
use volt_platform_windows::testing::{self, VK_ESCAPE, VK_RETURN};
use volt_platform_windows::window::Window;

const HOTKEY: &str = "Ctrl+Alt+Shift+F22";
/// Fond sombre de la barre (#17191e), au format 0xBBGGRR.
const SURFACE: u32 = 0x1E_19_17;

struct Volt {
    child: Child,
    dir: PathBuf,
}

impl Volt {
    fn start() -> Self {
        let dir = std::env::temp_dir().join(format!("volt-e2e-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_volt"), dir.join("volt.exe")).unwrap();
        std::fs::write(dir.join("portable.txt"), "").unwrap();
        std::fs::write(
            dir.join("data/settings.toml"),
            format!("hotkey = '{HOTKEY}'\ntheme = 'dark'\nlanguage = 'fr'"),
        )
        .unwrap();
        let child = Command::new(dir.join("volt.exe")).spawn().unwrap();
        Self { child, dir }
    }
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
    let shot = window.capture().unwrap();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
    let mut png = png::Encoder::new(file, shot.width, shot.height);
    png.set_color(png::ColorType::Rgba);
    png.write_header()
        .unwrap()
        .write_image_data(&shot.rgba)
        .unwrap();
}

#[test]
fn hotkey_type_and_launch() {
    let limit = Duration::from_secs(10);
    let volt = Volt::start();
    let hotkey = Hotkey::parse(HOTKEY).unwrap();

    // L'appli démarre masquée : le premier appui qui ouvre la barre prouve que le
    // raccourci est actif.
    let bar = wait("première ouverture", Duration::from_secs(30), || {
        testing::press_hotkey(hotkey).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        testing::find_window("Volt").filter(|w| w.is_visible())
    });
    wait("focus", limit, || bar.has_focus().then_some(()));
    save(bar, "1-vide");

    testing::type_text("été 12*12").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    save(bar, "2-accents");
    testing::press(VK_ESCAPE).unwrap();
    wait("fermeture", limit, || (!bar.is_visible()).then_some(()));

    let mut times = Vec::new();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(60));
        let start = Instant::now();
        testing::press_hotkey(hotkey).unwrap();
        // Mesure ce que voit l'utilisateur : la couleur réellement à l'écran.
        wait("barre affichée", limit, || {
            (bar.is_visible() && bar.pixel_on_screen(300, 50).ok() == Some(SURFACE)).then_some(())
        });
        times.push(start.elapsed());
        wait("focus", limit, || bar.has_focus().then_some(()));
        testing::press(VK_ESCAPE).unwrap();
        wait("fermeture", limit, || (!bar.is_visible()).then_some(()));
    }
    times.sort();
    println!(
        "MESURE raccourci → barre visible : p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms ({} mesures)",
        times[20].as_secs_f64() * 1e3,
        times[38].as_secs_f64() * 1e3,
        times[39].as_secs_f64() * 1e3,
        times.len()
    );

    testing::press_hotkey(hotkey).unwrap();
    wait("focus", limit, || bar.has_focus().then_some(()));
    testing::type_text("notpad").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    save(bar, "3-applis");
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
    let _ = Command::new("taskkill")
        .args(["/IM", "notepad.exe", "/F"])
        .output();

    let usage = std::fs::read_to_string(volt.dir.join("data/usage.toml")).unwrap();
    assert!(usage.contains("app:"), "{usage}");
}
