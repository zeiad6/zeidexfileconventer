//! On-demand engine downloader for Lite installs (strictly user-initiated, SHA-256 verified).
//!
//! Uses the pinned URLs and digests in `packaging/engines.json` and writes only into the user's
//! `app_local_data_dir/engines/` folder. No networking crate is linked: downloads invoke the OS
//! `curl` binary only when the user clicks Download in the Engines panel.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use zeidex_core::sha256;
use zeidex_core::tools::{self, Tool};

const ENGINES_JSON: &str = include_str!("../../../packaging/engines.json");

#[derive(Deserialize)]
struct Manifest {
    platforms: HashMap<String, PlatformEntry>,
    models: HashMap<String, ModelEntry>,
}

#[derive(Deserialize)]
struct PlatformEntry {
    components: HashMap<String, ComponentEntry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ComponentEntry {
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub kind: String,
}

#[derive(Clone, Deserialize)]
struct ModelEntry {
    name: String,
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Clone, Serialize)]
pub struct DownloadProgress {
    pub id: String,
    pub stage: &'static str,
    pub percent: Option<u8>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub speed_bps: Option<u64>,
    pub detail: Option<String>,
}

fn platform_key() -> Option<&'static str> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("windows-x64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x64")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("linux-arm64")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("osx-x64")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("osx-arm64")
    } else {
        None
    }
}

fn manifest() -> Option<Manifest> {
    serde_json::from_str(ENGINES_JSON).ok()
}

fn component_key(slug: &str) -> &str {
    match slug {
        "vips" | "vipsheader" => "libvips",
        "ffprobe" if cfg!(not(target_os = "macos")) => "ffmpeg",
        other => other,
    }
}

/// A spec may only reach the downloader when it is fully pinned: an HTTPS URL, a 64-hex
/// SHA-256 and a positive expected size. A manifest entry that loses any of those (a bad
/// edit to `engines.json`) must fail closed here instead of degrading into an unverified
/// or unbounded download (`fetch_and_verify` treats size 0 as "unknown").
fn spec_is_fully_pinned(entry: &ComponentEntry) -> bool {
    entry.url.starts_with("https://")
        && entry.size > 0
        && entry.sha256.len() == 64
        && entry.sha256.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Returns the pinned download spec for `slug` on the current platform, if a portable archive
/// exists in `packaging/engines.json`.
pub fn download_spec(slug: &str) -> Option<ComponentEntry> {
    let key = platform_key()?;
    let doc = manifest()?;
    let plat = doc.platforms.get(key)?;
    let comp_name = component_key(slug);
    let entry = plat.components.get(comp_name)?.clone();
    // Only extractable archives / single binaries are supported on-demand; DMG/MSI require full
    // system installers and stay on the `install_engine` terminal path.
    if spec_is_fully_pinned(&entry) && matches!(entry.kind.as_str(), "zip" | "tar.gz" | "tar.xz" | "raw" | "raw.gz") {
        Some(entry)
    } else {
        None
    }
}

pub fn local_engines_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(tools::normalize_engine_path(&base.join("engines")))
}

fn emit_stage(app: &AppHandle, id: &str, stage: &'static str, detail: Option<String>) {
    let _ = app.emit(
        "engine-download",
        DownloadProgress {
            id: id.to_string(),
            stage,
            percent: None,
            downloaded_bytes: None,
            total_bytes: None,
            speed_bps: None,
            detail,
        },
    );
}

fn fetch_and_verify(
    app: &AppHandle,
    id: &str,
    url: &str,
    expected_sha256: &str,
    expected_size: u64,
    dest: &Path,
) -> Result<(), String> {
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut cmd = Command::new(curl);
    cmd.args(["-fsSL", "--retry", "2", "--connect-timeout", "20", "--max-time", "3600"]).args([
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
    ]);
    if expected_size > 0 {
        cmd.arg("--max-filesize").arg(expected_size.to_string());
    }
    cmd.arg(url).arg("-o").arg(dest).stdin(Stdio::null()).stdout(Stdio::null());
    hide_window(&mut cmd);

    let stop = Arc::new(AtomicBool::new(false));
    let monitor_stop = Arc::clone(&stop);
    let monitor_app = app.clone();
    let monitor_id = id.to_string();
    let monitor_dest = dest.to_path_buf();
    let handle = std::thread::spawn(move || {
        let started = Instant::now();
        while !monitor_stop.load(Ordering::Relaxed) {
            if let Ok(meta) = fs::metadata(&monitor_dest) {
                let bytes = meta.len();
                let secs = started.elapsed().as_secs_f64().max(0.1);
                let speed = (bytes as f64 / secs) as u64;
                let pct = bytes.saturating_mul(100).checked_div(expected_size).unwrap_or(0).min(99) as u8;
                let _ = monitor_app.emit(
                    "engine-download",
                    DownloadProgress {
                        id: monitor_id.clone(),
                        stage: "downloading",
                        percent: Some(pct),
                        downloaded_bytes: Some(bytes),
                        total_bytes: Some(expected_size),
                        speed_bps: Some(speed),
                        detail: None,
                    },
                );
            }
            std::thread::sleep(Duration::from_millis(160));
        }
    });

    let out = cmd.output().map_err(|e| format!("failed to run {curl}: {e}"));
    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();

    let out = out?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() { format!("download failed ({})", out.status) } else { stderr });
    }
    if expected_size > 0 {
        let actual = fs::metadata(dest).map_err(|e| format!("downloaded file missing: {e}"))?.len();
        if actual != expected_size {
            let _ = fs::remove_file(dest);
            return Err(format!("download size mismatch: expected {expected_size} bytes, got {actual}"));
        }
    }
    verify_sha256(dest, expected_sha256).inspect_err(|_| {
        let _ = fs::remove_file(dest);
    })
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// An archive member must stay under the extraction root on every platform.
fn is_safe_member_path(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    // Reject `C:...` drive-relative names as well as ordinary parent traversal.
    if name.as_bytes().get(1) == Some(&b':') {
        return false;
    }
    !name.split(['/', '\\']).any(|part| part == "..")
}

const MAX_ARCHIVE_ENTRIES: usize = 200_000;
const MAX_EXTRACTED_FILES: usize = 200_000;
const MAX_EXTRACTED_BYTES: u64 = 6 * 1024 * 1024 * 1024;

fn validate_member_paths(listing: &str, context: &str) -> Result<(), String> {
    let mut count = 0usize;
    for raw in listing.lines() {
        let name = raw.trim_end_matches('\r');
        if name.is_empty() {
            continue;
        }
        if !is_safe_member_path(name) {
            return Err(format!("{context} archive contains an unsafe path: {name}"));
        }
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(format!("{context} archive has more than {MAX_ARCHIVE_ENTRIES} entries"));
        }
    }
    if count == 0 {
        return Err(format!("{context} archive is empty"));
    }
    Ok(())
}

fn run_listing(cmd: &mut Command, label: &str) -> Result<String, String> {
    hide_window(cmd);
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{label} listing failed: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("{label} listing failed: {stderr}"));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{label} archive listing is not valid UTF-8"))
}

fn validate_verbose_listing(listing: &str, context: &str) -> Result<(), String> {
    for line in listing.lines() {
        if let Some(first) = line.chars().next() {
            if matches!(first, 'l' | 'h' | 'c' | 'b' | 'p') {
                return Err(format!("{context} archive contains symbolic links or special files"));
            }
        }
    }
    Ok(())
}

fn validate_archive_members(archive: &Path, kind: &str) -> Result<(), String> {
    match kind {
        "tar.gz" | "tar.xz" => {
            let mut names = Command::new("tar");
            names.arg("-tf").arg(archive);
            let listing = run_listing(&mut names, "tar")?;
            validate_member_paths(&listing, "tar")?;
            let mut verbose = Command::new("tar");
            verbose.arg("-tvf").arg(archive);
            let listing = run_listing(&mut verbose, "tar")?;
            validate_verbose_listing(&listing, "tar")
        }
        "zip" => {
            #[cfg(windows)]
            {
                let mut names = Command::new("tar");
                names.arg("-tf").arg(archive);
                let listing = run_listing(&mut names, "zip")?;
                validate_member_paths(&listing, "zip")?;
                let mut verbose = Command::new("tar");
                verbose.arg("-tvf").arg(archive);
                let listing = run_listing(&mut verbose, "zip")?;
                validate_verbose_listing(&listing, "zip")
            }
            #[cfg(not(windows))]
            {
                let mut names = Command::new("unzip");
                names.arg("-Z1").arg(archive);
                let listing = run_listing(&mut names, "zip")?;
                validate_member_paths(&listing, "zip")?;
                let mut verbose = Command::new("unzip");
                verbose.arg("-Z").arg(archive);
                let listing = run_listing(&mut verbose, "zip")?;
                validate_verbose_listing(&listing, "zip")
            }
        }
        _ => Ok(()),
    }
}

/// Rejects links/special files and caps the unpacked tree so a corrupted or malicious archive
/// cannot activate links or exhaust the disk before the engine is swapped into place.
fn validate_extracted_tree(root: &Path) -> Result<(), String> {
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0usize;
    let mut bytes = 0u64;
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                return Err(format!("archive contains a symbolic link: {}", path.display()));
            }
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
                if files > MAX_EXTRACTED_FILES || bytes > MAX_EXTRACTED_BYTES {
                    return Err("archive expands beyond the allowed file count or size".into());
                }
            } else {
                return Err(format!("archive contains an unsupported file type: {}", path.display()));
            }
        }
    }
    if files == 0 {
        return Err("archive contains no files".into());
    }
    Ok(())
}

/// Hashes `path` and compares it with the pinned digest. Called twice per install: once after
/// the download and again immediately before extraction, so a file swapped in between (or a
/// second installer racing on the same staging folder) never reaches the extractor.
fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let actual = sha256::of_reader(file).map_err(|e| e.to_string())?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!("SHA-256 mismatch: expected {expected}, got {actual}"));
    }
    Ok(())
}

fn extract_archive(archive: &Path, kind: &str, target: &Path, comp_name: &str) -> Result<(), String> {
    validate_archive_members(archive, kind)?;
    fs::create_dir_all(target).map_err(|e| e.to_string())?;
    match kind {
        "raw" => {
            let dst = target.join(comp_name);
            fs::copy(archive, &dst).map_err(|e| e.to_string())?;
            make_executable(&dst);
            Ok(())
        }
        "raw.gz" => {
            use std::io::{Read, Write};
            let dst = target.join(comp_name);
            let mut file = fs::File::create(&dst).map_err(|e| e.to_string())?;
            let mut cmd = Command::new("gzip");
            cmd.args(["-dc"]).arg(archive).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            hide_window(&mut cmd);
            // Stream the decompression with the byte budget enforced *during* extraction
            // (the post-extraction tree walk would only notice a gzip bomb after the disk
            // filled), and drain stderr on a thread so a chatty gzip cannot deadlock
            // against a full pipe.
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let _ = fs::remove_file(&dst);
                    return Err(format!("gzip failed: {e}"));
                }
            };
            let mut stderr_pipe = child.stderr.take();
            let err_thread = std::thread::spawn(move || {
                let mut text = String::new();
                if let Some(pipe) = stderr_pipe.as_mut() {
                    let mut buf = [0u8; 8192];
                    loop {
                        match pipe.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if text.len() < 64 * 1024 {
                                    let take = (64 * 1024 - text.len()).min(n);
                                    text.push_str(&String::from_utf8_lossy(&buf[..take]));
                                }
                            }
                        }
                    }
                }
                text
            });
            let mut out = match child.stdout.take() {
                Some(s) => s,
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = err_thread.join();
                    let _ = fs::remove_file(&dst);
                    return Err("gzip extraction failed: no output stream".into());
                }
            };
            let mut total = 0u64;
            let mut failure: Option<String> = None;
            {
                let mut sink = std::io::BufWriter::new(&mut file);
                let mut buf = [0u8; 64 * 1024];
                loop {
                    match out.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            total += n as u64;
                            if total > MAX_EXTRACTED_BYTES {
                                failure = Some(format!(
                                    "gzip extraction exceeds the {MAX_EXTRACTED_BYTES} byte safety limit"
                                ));
                                break;
                            }
                            if let Err(e) = sink.write_all(&buf[..n]) {
                                failure = Some(format!("gzip extraction failed: {e}"));
                                break;
                            }
                        }
                        Err(e) => {
                            failure = Some(format!("gzip extraction failed: {e}"));
                            break;
                        }
                    }
                }
                if failure.is_none() {
                    if let Err(e) = sink.flush() {
                        failure = Some(format!("gzip extraction failed: {e}"));
                    }
                }
            }
            drop(out);
            if let Some(message) = failure {
                let _ = child.kill();
                let _ = child.wait();
                let _ = err_thread.join();
                let _ = fs::remove_file(&dst);
                return Err(message);
            }
            let status = child.wait().map_err(|e| format!("gzip failed: {e}"))?;
            let stderr = err_thread.join().unwrap_or_default();
            if !status.success() {
                let _ = fs::remove_file(&dst);
                return Err(format!("gzip extraction failed: {}", stderr.trim()));
            }
            if total == 0 {
                let _ = fs::remove_file(&dst);
                return Err("gzip extraction produced no output".into());
            }
            drop(file);
            make_executable(&dst);
            Ok(())
        }
        "tar.gz" | "tar.xz" => {
            let mut cmd = Command::new("tar");
            cmd.arg("-xf").arg(archive).arg("-C").arg(target).stdin(Stdio::null());
            hide_window(&mut cmd);
            let out = cmd.output().map_err(|e| format!("tar failed: {e}"))?;
            if !out.status.success() {
                return Err(format!("tar extraction failed: {}", String::from_utf8_lossy(&out.stderr)));
            }
            validate_extracted_tree(target)?;
            flatten_single_subdir(target)?;
            mark_tree_executables(target);
            Ok(())
        }
        "zip" => {
            if let Some(seven) = tools::locate(Tool::SevenZip) {
                let mut cmd = Command::new(seven);
                cmd.args(["x", "-y"]).arg(format!("-o{}", target.display())).arg(archive).stdin(Stdio::null());
                hide_window(&mut cmd);
                let out = cmd.output().map_err(|e| format!("7z failed: {e}"))?;
                if !out.status.success() {
                    return Err(format!("7z extraction failed: {}", String::from_utf8_lossy(&out.stderr)));
                }
            } else if cfg!(windows) {
                let mut cmd = Command::new("tar");
                cmd.args(["-xf"]).arg(archive).arg("-C").arg(target).stdin(Stdio::null());
                hide_window(&mut cmd);
                let out = cmd.output().map_err(|e| format!("tar failed: {e}"))?;
                if !out.status.success() {
                    return Err(format!("zip extraction failed: {}", String::from_utf8_lossy(&out.stderr)));
                }
            } else {
                let mut cmd = Command::new("unzip");
                cmd.args(["-q", "-o"]).arg(archive).arg("-d").arg(target).stdin(Stdio::null());
                hide_window(&mut cmd);
                let out = cmd.output().map_err(|e| format!("unzip failed: {e}"))?;
                if !out.status.success() {
                    return Err(format!("unzip failed: {}", String::from_utf8_lossy(&out.stderr)));
                }
            }
            validate_extracted_tree(target)?;
            flatten_single_subdir(target)?;
            mark_tree_executables(target);
            Ok(())
        }
        other => Err(format!("unsupported archive kind: {other}")),
    }
}

/// Unwraps a single top-level wrapper folder (common in GitHub release zips/tarballs) so
/// `tools::with_engine_bins` sees `<engine>/bin` or `<engine>/<exe>` directly.
fn flatten_single_subdir(dir: &Path) -> Result<(), String> {
    let entries: Vec<PathBuf> = fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    if entries.len() == 1 && entries[0].is_dir() {
        let inner = &entries[0];
        let has_known_layout =
            inner.file_name().is_some_and(|n| matches!(n.to_str(), Some("bin" | "lib" | "Library" | "program")));
        if !has_known_layout {
            for child in fs::read_dir(inner).map_err(|e| e.to_string())?.flatten() {
                let dst = dir.join(child.file_name());
                fs::rename(child.path(), dst).map_err(|e| e.to_string())?;
            }
            let _ = fs::remove_dir(inner);
        }
    }
    Ok(())
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(path) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = fs::set_permissions(path, perms);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn mark_tree_executables(root: &Path) {
    #[cfg(unix)]
    {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_none() || p.parent().and_then(|d| d.file_name()).is_some_and(|n| n == "bin")
                {
                    make_executable(&p);
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = root;
    }
}

/// Moves the current engine aside and activates the freshly extracted tree. If activation fails
/// the old engine is put back so a failed update never destroys a working install.
fn swap_extracted(extracted: &Path, target: &Path, backup: &Path) -> Result<(), String> {
    let had_target = target.exists();
    if had_target {
        fs::rename(target, backup).map_err(|e| format!("could not move existing engine aside: {e}"))?;
    }
    if let Err(e) = fs::rename(extracted, target) {
        if had_target {
            let _ = fs::rename(backup, target);
        }
        return Err(format!("could not activate extracted engine: {e}"));
    }
    Ok(())
}

fn restore_backup(target: &Path, backup: &Path) {
    let _ = fs::remove_dir_all(target);
    if backup.exists() {
        let _ = fs::rename(backup, target);
    }
}

/// One install at a time: two clicks (or a background batch plus a click) must not share a
/// staging folder, where one could delete the archive the other is about to extract.
static INSTALLING: Mutex<()> = Mutex::new(());

/// Downloads, verifies SHA-256, extracts, and registers an optional engine inside the user's
/// `app_local_data_dir/engines/` folder.
pub fn download_and_install(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    let _guard = INSTALLING.lock().unwrap_or_else(|e| e.into_inner());
    let tool = Tool::by_slug(id).ok_or_else(|| format!("unknown engine `{id}`"))?;
    let spec = download_spec(id).ok_or_else(|| format!("no portable archive configured for `{id}`"))?;
    let root = local_engines_dir(app)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let staging = root.join(format!(".staging-{id}-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

    let result = (|| -> Result<PathBuf, String> {
        let archive = staging.join(format!("{id}.archive"));
        emit_stage(app, id, "downloading", None);
        fetch_and_verify(app, id, &spec.url, &spec.sha256, spec.size, &archive)?;
        emit_stage(app, id, "extracting", None);
        // Re-hash immediately before the extractor opens the file: the first check only proves
        // what the downloader wrote, not what is on disk at extraction time.
        verify_sha256(&archive, &spec.sha256)?;

        // Extract into staging and swap only after the whole archive passed validation. The live
        // engine folder is never deleted before the replacement is ready.
        let extracted = staging.join("extracted");
        extract_archive(&archive, &spec.kind, &extracted, component_key(id))?;

        // Whisper also requires the tiny GGML model file in `engines/models/`. Download it into
        // staging before touching the live engine folder so a failed model download rolls back.
        let pending_model = if tool == Tool::Whisper && tools::whisper_model().is_none() {
            if let Some(model) = manifest().and_then(|m| m.models.get("whisper-tiny").cloned()) {
                let model_dir = root.join("models");
                let model_dst = model_dir.join(&model.name);
                let tmp_model = staging.join(&model.name);
                emit_stage(app, id, "downloading", Some(model.name.clone()));
                fetch_and_verify(app, id, &model.url, &model.sha256, model.size, &tmp_model)?;
                verify_sha256(&tmp_model, &model.sha256)?;
                Some((tmp_model, model_dir, model_dst))
            } else {
                None
            }
        } else {
            None
        };

        let target = root.join(component_key(id));
        let backup = root.join(format!(".backup-{}-{}-{stamp}", component_key(id), std::process::id()));
        let _ = fs::remove_dir_all(&backup);
        swap_extracted(&extracted, &target, &backup)?;

        let model_result = (|| -> Result<(), String> {
            if let Some((tmp_model, model_dir, model_dst)) = &pending_model {
                fs::create_dir_all(model_dir).map_err(|e| e.to_string())?;
                if model_dst.exists() {
                    return Err(format!("model destination already exists: {}", model_dst.display()));
                }
                fs::rename(tmp_model, model_dst).map_err(|e| format!("could not install model: {e}"))?;
            }
            Ok(())
        })();
        if let Err(e) = model_result {
            restore_backup(&target, &backup);
            return Err(e);
        }
        let _ = fs::remove_dir_all(&backup);

        tools::register_bundle_dir(root.clone());
        tools::clear_probe_cache();

        let located = tools::locate(tool).unwrap_or(target);
        emit_stage(app, id, "done", Some(located.to_string_lossy().into_owned()));
        Ok(located)
    })();

    let _ = fs::remove_dir_all(&staging);
    if let Err(ref e) = result {
        emit_stage(app, id, "failed", Some(e.clone()));
    }
    result
}

/// Downloads every missing portable engine available for the active platform sequentially.
pub fn download_all_missing(app: &AppHandle) -> Result<Vec<String>, String> {
    let mut installed = Vec::new();
    let mut seen_components = HashSet::new();
    for tool in Tool::ALL {
        if tools::locate(tool).is_some() {
            continue;
        }
        let slug = tool.slug();
        if download_spec(slug).is_none() {
            continue;
        }
        let key = component_key(slug).to_string();
        if !seen_components.insert(key) {
            continue;
        }
        download_and_install(app, slug)?;
        installed.push(slug.to_string());
    }
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_json_parses_with_sha256_digests() {
        let doc = manifest().expect("packaging/engines.json must parse");
        assert!(!doc.platforms.is_empty());
        for (plat, entry) in &doc.platforms {
            for (name, comp) in &entry.components {
                assert_eq!(comp.sha256.len(), 64, "{plat}/{name} has invalid sha256");
                assert!(comp.url.starts_with("https://"), "{plat}/{name} must use https");
                assert!(comp.size > 0, "{plat}/{name} has no expected size");
            }
        }
        for (name, model) in &doc.models {
            assert_eq!(model.sha256.len(), 64, "model {name} has invalid sha256");
            assert!(model.url.starts_with("https://"), "model {name} must use https");
            assert!(model.size > 0, "model {name} has no expected size");
        }
    }

    #[test]
    fn only_fully_pinned_specs_reach_the_downloader() {
        let good = ComponentEntry {
            url: "https://example.com/engine.zip".into(),
            sha256: "a".repeat(64),
            size: 1234,
            kind: "zip".into(),
        };
        assert!(spec_is_fully_pinned(&good));
        for bad in [
            ComponentEntry { url: "http://example.com/e.zip".into(), ..good.clone() },
            ComponentEntry { sha256: "xyz".into(), ..good.clone() },
            ComponentEntry { sha256: "g".repeat(64), ..good.clone() },
            ComponentEntry { size: 0, ..good.clone() },
        ] {
            assert!(!spec_is_fully_pinned(&bad), "unpinned spec must fail closed: {bad:?}");
        }
    }

    #[test]
    fn rejects_unsafe_archive_member_paths() {
        for bad in ["", "../evil", "dir/../../evil", "/etc/passwd", "\\evil", "C:\\evil", "C:evil", "a\0b"] {
            assert!(!is_safe_member_path(bad), "{bad:?} must be rejected");
        }
        for good in ["ffmpeg", "bin/tool.exe", "./bin/lib.so", "dir\\file.dll"] {
            assert!(is_safe_member_path(good), "{good:?} must be accepted");
        }
        assert!(validate_member_paths("../evil\nbin/tool\n", "test").is_err());
        assert!(validate_member_paths("", "test").is_err());
        assert!(validate_member_paths("bin/tool\nlib/libx.so\n", "test").is_ok());
        assert!(validate_verbose_listing("lrwxrwxrwx 0 0 0 Jan 1 00:00 link -> /etc/passwd\n", "zip").is_err());
        assert!(validate_verbose_listing("-rwxr-xr-x 0 0 123 Jan 1 00:00 bin/tool\n", "zip").is_ok());
    }

    fn scratch(name: &str) -> PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        std::env::temp_dir().join(format!("zeidex-engine-manager-{}-{name}-{stamp}", std::process::id()))
    }

    #[test]
    fn validates_extracted_tree_and_swap_keeps_backup() {
        let root = scratch("tree");
        let extracted = root.join("extracted");
        fs::create_dir_all(extracted.join("bin")).unwrap();
        fs::write(extracted.join("bin").join("tool.exe"), b"new").unwrap();
        validate_extracted_tree(&extracted).expect("regular files are accepted");

        let empty = root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(validate_extracted_tree(&empty).is_err());

        let target = root.join("tool");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("old.txt"), b"old").unwrap();
        let backup = root.join("backup");
        swap_extracted(&extracted, &target, &backup).unwrap();
        assert!(target.join("bin").join("tool.exe").exists());
        assert!(!target.join("old.txt").exists());
        assert!(backup.join("old.txt").exists());
        restore_backup(&target, &backup);
        assert!(target.join("old.txt").exists());
        assert!(!target.join("bin").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn extracted_tree_rejects_symlinks() {
        let root = scratch("symlink");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("file"), b"data").unwrap();
        std::os::unix::fs::symlink("file", root.join("link")).unwrap();
        assert!(validate_extracted_tree(&root).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
