//! Tauri build script.
//!
//! A native build runs `tauri-build`, which embeds the icon, version block and application
//! manifest into a Windows resource. That step shells out to a resource compiler and
//! preprocesses the generated `.rc` against the Windows SDK, so it cannot work when a Linux or
//! macOS host cross-checks the Windows target (`cargo check --target x86_64-pc-windows-msvc`,
//! used to type-check `win_drag_hook.rs`). There is no switch for it in `tauri-build`, so the
//! cross-check emits the same `cfg` directives and skips only the resources.
//!
//! A release cross build is different: its exe ships to users, so it must carry the icon and
//! manifest. `ZEIDEX_CROSS_RESOURCES=1` opts that build into the full path; embed-resource then
//! drives `llvm-rc`, which the cross toolchain already provides.

fn main() {
    if cross_checking_windows() && std::env::var_os("ZEIDEX_CROSS_RESOURCES").is_none() {
        println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
        // `tauri-build` aliases `desktop`/`mobile` from the target OS; repeat them here so the
        // cross-check compiles the same `#[cfg(desktop)]` code the native build does.
        println!("cargo:rustc-check-cfg=cfg(desktop)");
        println!("cargo:rustc-check-cfg=cfg(mobile)");
        println!("cargo:rustc-cfg=desktop");
        println!("cargo:warning=cross-checking the Windows target: icon and manifest resources skipped");
        return;
    }
    tauri_build::build();
    link_resource_into_tests();
}

/// `tauri-build` (through `embed-resource`) attaches the Windows icon/version/manifest resource
/// only to `bin` targets. The unit-test harness is built from the library target, so without the
/// resource it has no Common-Controls 6 manifest: Windows resolves `comctl32.dll` v5, and loading
/// the test binary dies with `STATUS_ENTRYPOINT_NOT_FOUND` on `TaskDialogIndirect` (pulled in by
/// the dialog plugin) before a single test runs.
///
/// The extra link argument MUST be test-scoped (`rustc-link-arg-tests`): a global
/// `rustc-link-arg` also feeds the normal `zeidex-app` bin, which already links tauri-build's
/// resource, producing two `VERSION` resources (CVT1100 duplicate resource / LNK1123) in the
/// release NSIS build.
fn link_resource_into_tests() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Ok(out_dir) = std::env::var("OUT_DIR") else { return };
    for name in ["libresource.a", "resource.lib"] {
        let path = std::path::Path::new(&out_dir).join(name);
        if path.is_file() {
            println!("cargo:rustc-link-arg-tests={}", path.display());
            return;
        }
    }
}

fn cross_checking_windows() -> bool {
    let host = std::env::var("HOST").unwrap_or_default();
    let target = std::env::var("TARGET").unwrap_or_default();
    target.contains("windows") && !host.contains("windows")
}
