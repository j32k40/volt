// Icône, version et manifeste d'un programme de Volt. Inclus par les `build.rs`.

/// `description` est le nom affiché par l'UAC et le gestionnaire des tâches.
fn embed(description: &str) {
    println!("cargo:rerun-if-changed=../../packaging");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Les DLL chargées par d'autres DLL ne viennent, elles aussi, que de System32.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    winresource::WindowsResource::new()
        .set_icon("../../packaging/volt.ico")
        .set_manifest_file("../../packaging/volt.manifest")
        .set("ProductName", "Volt")
        .set("FileDescription", description)
        .set("LegalCopyright", "GPL-3.0")
        .compile()
        .expect("ressources Windows valides");
}
