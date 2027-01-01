//! End-to-end checks for `zeidex-convert update` manifest source selection.
//!
//! The command must show the compile-time bundled registry regardless of a
//! `packaging/updates/manifest.json` present in the current working directory (an earlier build
//! silently preferred that CWD file while printing the "bundled" heading). An explicit
//! `--manifest PATH` may list another file, but only with an external/unverified label.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_zeidex-convert")
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "zeidex-cli-update-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

const FAKE: &str = r#"{
  "manifest_version": 1,
  "packages": [
    {
      "id": "evil.masquerade",
      "name": "EVIL-MASQUERADE-PKG",
      "platform": "linux",
      "version": "9.9.9",
      "version_code": 999,
      "url": "https://evil.example/zeidex-fake",
      "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }
  ]
}"#;

fn fake_manifest(dir: &std::path::Path) -> PathBuf {
    let p = dir.join("packaging/updates");
    std::fs::create_dir_all(&p).unwrap();
    let file = p.join("manifest.json");
    std::fs::write(&file, FAKE).unwrap();
    file
}

#[test]
fn update_ignores_a_manifest_placed_in_the_current_directory() {
    let cwd = scratch("cwd");
    fake_manifest(&cwd);

    let out = Command::new(bin()).arg("update").current_dir(&cwd).output().expect("run zeidex-convert update");
    assert!(out.status.success(), "update exited {:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(stdout.contains("Bundled release manifest"), "expected the bundled heading, got:\n{stdout}");
    assert!(stdout.contains("1.3.0"), "bundled Android entry should be listed, got:\n{stdout}");
    assert!(
        !stdout.contains("EVIL-MASQUERADE-PKG"),
        "a CWD manifest must never replace the bundled registry:\n{stdout}"
    );
    assert!(!stdout.contains("evil.example"), "fake URLs must not be printed:\n{stdout}");

    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn update_explicit_manifest_space_form_is_labelled_external() {
    let cwd = scratch("explicit-space");
    let manifest = fake_manifest(&cwd);

    let out = Command::new(bin())
        .args(["update", "--manifest"])
        .arg(&manifest)
        .current_dir(&cwd)
        .output()
        .expect("run update --manifest PATH");
    assert!(out.status.success(), "explicit manifest failed: {:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(stdout.contains("EXTERNAL manifest"), "{stdout}");
    assert!(stdout.contains("EVIL-MASQUERADE-PKG"), "{stdout}");
    assert!(stdout.contains("evil.example"), "{stdout}");

    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn update_help_prints_usage_without_error() {
    let out = Command::new(bin()).args(["update", "--help"]).output().expect("run update --help");
    assert!(out.status.success(), "update --help exited {:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("update [--manifest PATH]"), "{stdout}");
    assert!(String::from_utf8_lossy(&out.stderr).is_empty(), "help must not print an error");
}

#[test]
fn update_explicit_manifest_equals_form_is_supported() {
    let cwd = scratch("explicit-eq");
    let manifest = fake_manifest(&cwd);
    let flag = format!("--manifest={}", manifest.display());

    let out =
        Command::new(bin()).arg("update").arg(flag).current_dir(&cwd).output().expect("run update --manifest=PATH");
    assert!(out.status.success(), "equals form failed: {:?}", out.status);
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(stdout.contains("EXTERNAL manifest"), "{stdout}");
    assert!(stdout.contains("EVIL-MASQUERADE-PKG"), "{stdout}");

    let _ = std::fs::remove_dir_all(&cwd);
}
