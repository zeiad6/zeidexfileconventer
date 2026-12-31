//! Installer/resource configuration guards for the Tauri shell.
//!
//! This integration target also gives the package a real Cargo *test target*: the build script
//! scopes its Windows Common-Controls resource link to `rustc-link-arg-tests`, which Cargo only
//! accepts when at least one test target exists. The assertions themselves protect the NSIS
//! wiring that the release bundle depends on (hooks + icons + bilingual installer).

use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn nsis_hooks_and_icons_exist_and_are_referenced() {
    let root = root();
    let conf = std::fs::read_to_string(root.join("tauri.conf.json")).expect("tauri.conf.json must be readable");

    // The hook file the installer config points at must ship in the repo.
    assert!(conf.contains("windows/hooks.nsh"), "NSIS hooks path missing from config");
    assert!(root.join("windows/hooks.nsh").is_file(), "windows/hooks.nsh must exist");

    // The installer icon referenced by the NSIS block must be present.
    assert!(conf.contains("icons/icon.ico"), "installer icon reference missing");
    assert!(root.join("icons/icon.ico").is_file(), "icons/icon.ico must exist");
}

#[test]
fn installer_is_bilingual_english_and_arabic() {
    let conf = std::fs::read_to_string(root().join("tauri.conf.json")).unwrap();
    assert!(conf.contains("\"English\""), "English installer language required");
    assert!(conf.contains("\"Arabic\""), "Arabic installer language required");
}

#[test]
fn bundled_engine_resource_map_is_declared() {
    let conf = std::fs::read_to_string(root().join("tauri.conf.json")).unwrap();
    // The Windows setup relies on the staged engines/ tree being mapped into resources.
    assert!(conf.contains("\"engines/\""), "engines resource mapping required");
}
