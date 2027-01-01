//! Release manifest parsing and SHA-256 verification.
//!
//! The manifest lists every package the project ships (Android APK, Windows setup, Linux
//! AppImage, macOS DMG) with a SHA-256 that [`PackageUpdate::verify_file`] checks once a file
//! has been downloaded. `signature` / `signing_key_id` are carried for release tooling; this
//! zero-dependency parser validates manifest shape and checksums but does NOT verify Ed25519
//! publisher signatures. Desktop CLI `update` lists the bundled manifest (no download/install).

use crate::sha256;
use std::fs::File;
use std::io;
use std::path::Path;

pub const OFFICIAL_MANIFEST_URL: &str = "https://zeidexsoft.com/updates/manifest.json";
pub const FALLBACK_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/zeiad6/zeidexfileconventer/main/packaging/updates/manifest.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageUpdate {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub version: String,
    pub version_code: u64,
    pub url: String,
    pub sha256: String,
    pub signing_key_id: String,
    pub signature: String,
    pub changelog_ar: String,
    pub changelog_en: String,
    pub mandatory: bool,
}

impl PackageUpdate {
    /// Checks if this update has a higher version code than the currently running version.
    pub fn is_newer_than(&self, current_version_code: u64) -> bool {
        self.version_code > current_version_code
    }

    /// Checks that the downloaded package file matches the manifest's expected SHA-256 digest.
    /// This is an integrity checksum, not a publisher signature.
    pub fn verify_file(&self, path: &Path) -> io::Result<bool> {
        let f = File::open(path)?;
        let computed = sha256::of_reader(f)?;
        Ok(computed.eq_ignore_ascii_case(self.sha256.trim()))
    }
}

/// Verifies any file against an expected SHA-256 checksum string.
pub fn verify_file_checksum(path: &Path, expected_sha256: &str) -> io::Result<bool> {
    let f = File::open(path)?;
    let computed = sha256::of_reader(f)?;
    Ok(computed.eq_ignore_ascii_case(expected_sha256.trim()))
}

/// Parses the bundled release manifest (schema v1, zero-dependency parser).
///
/// Strict about structure: accepts only the v1 array layout (`manifest_version: 1`,
/// `"packages": [ ... ]`), walks only the object elements inside the `"packages"` array, and
/// handles JSON escapes, nested braces in strings, and arbitrary whitespace. Invalid entries are
/// ignored. Validates checksums/URLs/ids but does NOT verify Ed25519 publisher signatures.
pub fn parse_manifest(json: &str) -> Vec<PackageUpdate> {
    let Some(array_slice) = find_v1_packages_array(json) else {
        return Vec::new();
    };
    let mut packages = Vec::new();
    for block in split_top_level_objects(array_slice) {
        let id = extract_json_string(block, "id").unwrap_or_default();
        let name = extract_json_string(block, "name").unwrap_or_default();
        let platform = extract_json_string(block, "platform").unwrap_or_default();
        let version = extract_json_string(block, "version").unwrap_or_default();
        let version_code = extract_json_number(block, "version_code").unwrap_or(0);
        let url = extract_json_string(block, "url").unwrap_or_default();
        let sha256 = extract_json_string(block, "sha256").unwrap_or_default();
        let signing_key_id = extract_json_string(block, "signing_key_id").unwrap_or_default();
        let signature = extract_json_string(block, "signature").unwrap_or_default();
        let changelog_ar = extract_json_string(block, "changelog_ar").unwrap_or_default();
        let changelog_en = extract_json_string(block, "changelog_en").unwrap_or_default();
        let mandatory = extract_json_bool(block, "mandatory").unwrap_or(false);

        let pkg = PackageUpdate {
            id,
            name,
            platform,
            version,
            version_code,
            url,
            sha256,
            signing_key_id,
            signature,
            changelog_ar,
            changelog_en,
            mandatory,
        };
        if is_valid_package(&pkg) && !packages.iter().any(|p: &PackageUpdate| p.id == pkg.id) {
            packages.push(pkg);
        }
    }

    packages
}

/// Returns the slice inside the top-level `"packages": [ ... ]` array if the root object
/// declares `"manifest_version": 1`.
fn find_v1_packages_array(json: &str) -> Option<&str> {
    let trimmed = json.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return None;
    }
    let body = &trimmed[1..trimmed.len() - 1];
    let mut version_ok = false;
    let mut packages_slice: Option<&str> = None;

    for (key, value) in iter_object_fields(body) {
        match key.as_str() {
            "manifest_version" => {
                if value.trim() == "1" {
                    version_ok = true;
                } else {
                    return None;
                }
            }
            "packages" => {
                let v = value.trim();
                if !v.starts_with('[') || !v.ends_with(']') {
                    return None;
                }
                packages_slice = Some(&v[1..v.len() - 1]);
            }
            _ => {}
        }
    }

    if version_ok {
        packages_slice
    } else {
        None
    }
}

/// Skips a JSON string starting at the opening `"` and returns the index just past the closing `"`.
fn skip_json_string(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Unescapes a JSON string literal (including the surrounding quotes).
fn unescape_json_string(raw: &str) -> Option<String> {
    let inner = raw.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\x08'),
                'f' => out.push('\x0c'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let mut hex = String::with_capacity(4);
                    for _ in 0..4 {
                        hex.push(chars.next()?);
                    }
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Advances past a single JSON value (string, object, array, or primitive) starting at `start`.
fn skip_json_value(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let first = *bytes.get(start)?;
    match first {
        b'"' => skip_json_string(s, start),
        b'{' | b'[' => {
            let mut i = start + 1;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'"' => i = skip_json_string(s, i)?,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            if depth == 0 {
                Some(i)
            } else {
                None
            }
        }
        _ => {
            let mut i = start;
            while i < bytes.len() && !matches!(bytes[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                i += 1;
            }
            Some(i)
        }
    }
}

/// Iterates top-level `(key, raw_value)` pairs inside a JSON object body (without outer `{}`).
fn iter_object_fields(body: &str) -> Vec<(String, &str)> {
    let bytes = body.as_bytes();
    let mut fields = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'"' {
            break;
        }
        let Some(key_end) = skip_json_string(body, i) else { break };
        let Some(key) = unescape_json_string(&body[i..key_end]) else { break };
        i = key_end;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        if bytes.get(i) != Some(&b':') {
            break;
        }
        i += 1;
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        let Some(val_end) = skip_json_value(body, i) else { break };
        fields.push((key, &body[i..val_end]));
        i = val_end;
    }
    fields
}

/// Splits the interior of a JSON array into its top-level `{...}` object interiors.
fn split_top_level_objects(array_body: &str) -> Vec<&str> {
    let bytes = array_body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let Some(end) = skip_json_value(array_body, i) else { break };
        if bytes[i] == b'{' && bytes[end - 1] == b'}' {
            out.push(&array_body[i + 1..end - 1]);
        }
        i = end;
    }
    out
}

fn is_hex_len(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_https_url(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    // Reject every Unicode whitespace (e.g. U+00A0) as well as control characters: a
    // non-breaking space inside the authority would otherwise pass the ASCII-only checks.
    if rest.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Reject empty hosts and userinfo (`https://user:pass@host/...`).
    !authority.is_empty() && !authority.contains('@')
}

fn is_valid_package(pkg: &PackageUpdate) -> bool {
    if pkg.id.is_empty() || pkg.name.is_empty() || pkg.platform.is_empty() || pkg.version.is_empty() {
        return false;
    }
    if pkg.version_code == 0 || !is_https_url(&pkg.url) || !is_hex_len(pkg.sha256.trim(), 64) {
        return false;
    }
    let has_key = !pkg.signing_key_id.trim().is_empty();
    let has_sig = !pkg.signature.trim().is_empty();
    if has_key != has_sig {
        return false;
    }
    if has_sig && !is_hex_len(pkg.signature.trim(), 128) {
        return false;
    }
    true
}

fn extract_json_string(block: &str, key: &str) -> Option<String> {
    iter_object_fields(block).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| unescape_json_string(v))
}

fn extract_json_number(block: &str, key: &str) -> Option<u64> {
    iter_object_fields(block).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| v.trim().parse().ok())
}

fn extract_json_bool(block: &str, key: &str) -> Option<bool> {
    iter_object_fields(block).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| match v.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_packages_from_manifest() {
        let sample = r#"{
            "manifest_version": 1,
            "packages": [
                {
                    "id": "com.zeidex.convert",
                    "name": "Zeidex Convert Android",
                    "platform": "android",
                    "version": "1.1.0",
                    "version_code": 2,
                    "url": "https://zeidexsoft.com/downloads/zeidex-convert-v1.1.0.apk",
                    "sha256": "5003c67107dddab544e4185d50bcc89866551d621af23683231acc3b88b74010",
                    "changelog_ar": "تحديث",
                    "changelog_en": "Major performance update",
                    "mandatory": false
                }
            ]
        }"#;

        let pkgs = parse_manifest(sample);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "com.zeidex.convert");
        assert_eq!(pkgs[0].version_code, 2);
        assert!(pkgs[0].is_newer_than(1));
    }

    #[test]
    fn shipped_registry_has_real_digests_and_https_urls() {
        let json = include_str!("../../../packaging/updates/manifest.json");
        let pkgs = parse_manifest(json);

        assert!(pkgs.len() >= 3, "the registry must list every shipped package");
        for pkg in &pkgs {
            assert!(!pkg.id.is_empty());
            assert!(pkg.version_code > 0, "{} has no version code", pkg.id);
            assert!(pkg.url.starts_with("https://"), "{} downloads over plain HTTP", pkg.id);
            assert_eq!(pkg.sha256.len(), 64, "{} has a truncated digest", pkg.id);
            assert!(pkg.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{} has a non-hex digest", pkg.id);
            assert!(!pkg.sha256.contains("0123456789abcdef"), "{} still carries a placeholder digest", pkg.id);
        }
    }

    /// Reads the canonical desktop manifest and, when the Android submodule is
    /// checked out, its byte-identical copy from a repository root. A missing
    /// `android/` tree is reported as `None` instead of failing: core-only clones
    /// and source archives do not initialize the submodule.
    fn read_manifest_pair(repo_root: &Path) -> io::Result<(String, Option<String>)> {
        let desktop = std::fs::read_to_string(repo_root.join("packaging/updates/manifest.json"))?;
        let android_path = repo_root.join("android/updates/manifest.json");
        let android = match std::fs::read_to_string(&android_path) {
            Ok(text) => Some(text),
            // A non-recursive clone simply has no android/ working tree.
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok((desktop, android))
    }

    /// Returns an actionable error when the two manifest copies have drifted.
    fn ensure_manifests_identical(desktop: &str, android: &str) -> Result<(), String> {
        if desktop == android {
            return Ok(());
        }
        let first_diff = desktop.as_bytes().iter().zip(android.as_bytes()).position(|(a, b)| a != b);
        match first_diff {
            Some(byte) => Err(format!(
                "update manifests diverge at byte {byte} (desktop {} bytes, android {} bytes); \
                 packaging/updates/manifest.json and android/updates/manifest.json must stay byte-for-byte identical",
                desktop.len(),
                android.len()
            )),
            None => Err(format!(
                "update manifests diverge in length (desktop {} bytes, android {} bytes) while sharing a prefix; \
                 the two files must stay byte-for-byte identical",
                desktop.len(),
                android.len()
            )),
        }
    }

    fn manifest_scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zeidex-manifest-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn desktop_and_android_manifests_are_byte_identical() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (desktop, android) = read_manifest_pair(&repo_root)
            .expect("the in-repo packaging/updates/manifest.json must always be readable");
        let Some(android) = android else {
            // The Android submodule is optional for core-only work. CI checks it
            // out (so this assertion runs there) and the Android packaging job
            // also gates with a literal `cmp`; this skip only affects clones
            // made without `--recurse-submodules`.
            eprintln!(
                "skipping byte-identity check: android submodule not initialized \
                 (expected android/updates/manifest.json); run `git submodule update --init android`"
            );
            return;
        };
        ensure_manifests_identical(&desktop, &android).expect(
            "packaging/updates/manifest.json and android/updates/manifest.json must stay byte-for-byte identical",
        );
    }

    #[test]
    fn manifest_pair_loader_reports_missing_android_submodule_as_absent() {
        let root = manifest_scratch("missing-android");
        std::fs::create_dir_all(root.join("packaging/updates")).unwrap();
        std::fs::write(root.join("packaging/updates/manifest.json"), "{\"manifest_version\":1}").unwrap();
        let (desktop, android) = read_manifest_pair(&root).unwrap();
        assert!(desktop.contains("manifest_version"));
        assert!(android.is_none(), "an uninitialized android/ submodule must be reported as absent, not as an error");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_pair_loader_reads_both_copies_when_present() {
        let root = manifest_scratch("both-present");
        std::fs::create_dir_all(root.join("packaging/updates")).unwrap();
        std::fs::create_dir_all(root.join("android/updates")).unwrap();
        let body = "{\"manifest_version\":1,\"packages\":[]}";
        std::fs::write(root.join("packaging/updates/manifest.json"), body).unwrap();
        std::fs::write(root.join("android/updates/manifest.json"), body).unwrap();
        let (desktop, android) = read_manifest_pair(&root).unwrap();
        assert_eq!(android.as_deref(), Some(desktop.as_str()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn identity_check_detects_divergence_and_reports_position() {
        ensure_manifests_identical("{}", "{}").unwrap();
        let changed = ensure_manifests_identical("{\"a\":1}", "{\"a\":2}").unwrap_err();
        assert!(changed.contains("diverge at byte"), "{changed}");
        let length_only = ensure_manifests_identical("abc", "abcd").unwrap_err();
        assert!(length_only.contains("diverge in length"), "{length_only}");
    }

    #[test]
    fn shipped_manifest_declares_schema_v1_array_packages() {
        let json = include_str!("../../../packaging/updates/manifest.json");
        assert!(json.contains("\"manifest_version\": 1"));
        assert!(json.contains("\"packages\": ["));
        assert!(!json.contains("\"packages\": {"));
    }

    #[test]
    fn rejects_legacy_object_layout_and_non_v1() {
        let legacy = r#"{"packages": {"android": {"id":"com.zeidex.convert"}}}"#;
        assert!(parse_manifest(legacy).is_empty());
        let no_version = r#"{"packages": [{"id":"x","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://x/y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#;
        assert!(parse_manifest(no_version).is_empty());
    }

    #[test]
    fn accepts_minified_v1_and_rejects_other_versions() {
        let minified = r#"{"manifest_version":1,"packages":[{"id":"x","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://x/y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#;
        assert_eq!(parse_manifest(minified).len(), 1);
        for version in [0, 2, 10, 11] {
            let json = format!(r#"{{"manifest_version":{version},"packages":[]}}"#);
            assert!(parse_manifest(&json).is_empty(), "version {version} must be rejected");
        }
    }

    #[test]
    fn rejects_invalid_entries() {
        let bad = r#"{"manifest_version":1,"packages":[
            {"id":"a","name":"n","platform":"linux","version":"1","version_code":1,"url":"http://x/y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"id":"b","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://x/y","sha256":"ZZZZ"},
            {"id":"c","name":"n","platform":"linux","version":"1","version_code":0,"url":"https://x/y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"id":"d","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://user:pass@x/y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"id":"e","name":"n","platform":"linux","version":"1","version_code":1,"url":"https:///y","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
        ]}"#;
        assert!(parse_manifest(bad).is_empty());
    }

    #[test]
    fn rejects_non_ascii_whitespace_in_urls() {
        // U+00A0 (non-breaking space) is neither a control char nor ASCII space; it must not
        // smuggle extra authority/path characters past the URL check.
        let nbsp = "\u{00a0}";
        let json = format!(
            r#"{{"manifest_version":1,"packages":[
            {{"id":"x","name":"n","platform":"linux","version":"1","version_code":1,
              "url":"https://example.com/a{nbsp}b","sha256":"{digest}"}}
        ]}}"#,
            digest = "a".repeat(64)
        );
        assert!(parse_manifest(&json).is_empty(), "U+00A0 in a URL must be rejected");
    }

    #[test]
    fn ignores_id_outside_packages_and_handles_braces_in_strings() {
        let sample = r#"{
            "meta": {
                "id": "decoy",
                "name": "Decoy",
                "platform": "linux",
                "version": "9.9.9",
                "version_code": 999,
                "url": "https://example.com/decoy",
                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            "manifest_version": 1,
            "packages" : [
                {
                    "id" : "real.pkg",
                    "name" : "Real \"Pkg\"",
                    "platform" : "linux",
                    "version" : "1.0.0",
                    "version_code" : 1,
                    "url" : "https://example.com/real.AppImage",
                    "sha256" : "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "changelog_en" : "Fixed {braces} and \"quotes\"",
                    "mandatory" : true
                }
            ]
        }"#;
        let pkgs = parse_manifest(sample);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].id, "real.pkg");
        assert_eq!(pkgs[0].name, "Real \"Pkg\"");
        assert_eq!(pkgs[0].changelog_en, "Fixed {braces} and \"quotes\"");
        assert!(pkgs[0].mandatory);
    }

    #[test]
    fn rejects_mismatched_or_truncated_signature_fields() {
        let only_key = r#"{"manifest_version":1,"packages":[
            {"id":"a","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://example.com/a","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","signing_key_id":"key1"}
        ]}"#;
        assert!(parse_manifest(only_key).is_empty());

        let short_sig = r#"{"manifest_version":1,"packages":[
            {"id":"a","name":"n","platform":"linux","version":"1","version_code":1,"url":"https://example.com/a","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","signing_key_id":"key1","signature":"d24bf9dfb3f1b9acb0f48fb1940b3eacc3875cdb19e7869f4b1281fdecb9366e"}
        ]}"#;
        assert!(parse_manifest(short_sig).is_empty());
    }
}
