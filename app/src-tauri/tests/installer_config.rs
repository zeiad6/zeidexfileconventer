//! Installer/resource configuration guards for the Tauri shell.
//!
//! These assertions protect the NSIS wiring that the release bundle depends on (hooks + icons +
//! bilingual installer + clean uninstall of the engine tree unpacked after install).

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
fn uninstall_hook_removes_the_unpacked_engine_tree() {
    let hooks = std::fs::read_to_string(root().join("windows/hooks.nsh")).expect("windows/hooks.nsh must be readable");
    let start = hooks
        .find("!macro NSIS_HOOK_POSTUNINSTALL")
        .expect("a post-uninstall hook is required to clean up the unpacked engines");
    let end = hooks[start..].find("!macroend").expect("NSIS_HOOK_POSTUNINSTALL must have a matching !macroend");
    let body = &hooks[start..start + end];
    // engines.7z is expanded after installation, so NSIS does not track its files and the
    // uninstaller must remove the directory recursively itself after the app has stopped.
    assert!(
        body.contains("RMDir /r") && body.contains("$INSTDIR\\engines"),
        "NSIS_HOOK_POSTUNINSTALL must recursively remove $INSTDIR\\engines"
    );
    assert!(
        body.contains("RMDir \"$INSTDIR\"") || body.contains("RMDir /REBOOTOK \"$INSTDIR\""),
        "the install directory itself must be removed after its engines are gone"
    );
}

#[test]
fn bundled_engine_resource_map_is_declared() {
    let conf = std::fs::read_to_string(root().join("tauri.conf.json")).unwrap();
    // The Windows setup relies on the staged engines/ tree being mapped into resources.
    assert!(conf.contains("\"engines/\""), "engines resource mapping required");
}
