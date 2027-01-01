//! Defense-in-depth validation for archive trees produced by external extractors.
//!
//! 7-Zip already refuses classic path traversal (`../`, absolute names). This module checks
//! what an extractor can still preserve or fail to bound: links that escape the extraction
//! root, Windows junctions/reparse points, special files (FIFOs, sockets, devices), entry
//! count and uncompressed size. It walks the staged output *before* the runner renames it
//! into the user-visible folder.
//!
//! Policy: ordinary *relative* symlinks that stay inside the root are normal archive content
//! (software tarballs are full of them) and are preserved. An absolute link or a relative link
//! whose lexical target resolves outside the root is an escape attempt and rejects the whole
//! tree. Every link is checked against its own parent, so a chain that escapes must contain a
//! link whose own target escapes. The checks are std-only and operate on the extracted tree,
//! which keeps them testable without the external engine.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Upper bound on directory entries (files + folders) in one extracted archive tree.
/// Mirrors the desktop engine manager's archive budget.
pub const MAX_ENTRIES: usize = 200_000;
/// Upper bound on summed regular-file sizes. A runaway bomb is stopped before the tree is
/// committed; the staging directory is removed by the runner when this returns an error.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardError {
    TooManyEntries(usize),
    TooLarge(u64),
    Link(PathBuf),
    SpecialFile(PathBuf),
    Io(String),
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GuardError::TooManyEntries(limit) => {
                write!(f, "archive expands to more than {limit} entries")
            }
            GuardError::TooLarge(limit) => {
                write!(f, "archive expands beyond the {limit} byte safety limit")
            }
            GuardError::Link(p) => write!(
                f,
                "archive contains a link that escapes the extraction folder, an absolute link, or a reparse point: {}",
                p.display()
            ),
            GuardError::SpecialFile(p) => {
                write!(f, "archive contains a non-regular file (device/socket/fifo): {}", p.display())
            }
            GuardError::Io(e) => write!(f, "could not inspect extracted tree: {e}"),
        }
    }
}

impl From<std::io::Error> for GuardError {
    fn from(e: std::io::Error) -> Self {
        GuardError::Io(e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeStats {
    pub entries: usize,
    pub bytes: u64,
}

/// Validates a fully extracted archive tree with the production budgets.
pub fn validate_extracted_tree(root: &Path) -> Result<TreeStats, GuardError> {
    validate_limited(root, MAX_ENTRIES, MAX_BYTES)
}

/// Lexically normalizes `.`/`..` components without touching the filesystem, so a target that
/// does not exist yet (a dangling link) is still classified correctly.
fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// True when a symlink's target is relative and resolves (lexically) inside `root`.
/// Absolute targets are always rejected: a portable archive should use relative links, and an
/// absolute link cannot be guaranteed to point inside the staging tree on another machine.
fn link_target_is_contained(root: &Path, link_path: &Path) -> Result<bool, GuardError> {
    let target = fs::read_link(link_path)?;
    if target.is_absolute() {
        return Ok(false);
    }
    let parent = link_path.parent().unwrap_or(root);
    let resolved = normalize_lexical(&parent.join(&target));
    let root_norm = normalize_lexical(root);
    Ok(resolved.starts_with(&root_norm))
}

/// Windows directory junctions and other non-symlink reparse points are reported as ordinary
/// directories by `file_type()` but are followed by `read_dir`; reject them explicitly so the
/// walk never leaves the root through a mount point.
#[cfg(windows)]
fn is_non_symlink_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x00400;
    !meta.file_type().is_symlink() && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_non_symlink_reparse(_meta: &fs::Metadata) -> bool {
    false
}

/// Same walk with caller-chosen budgets, so tests can exercise the caps without creating
/// hundreds of thousands of files.
pub fn validate_limited(root: &Path, max_entries: usize, max_bytes: u64) -> Result<TreeStats, GuardError> {
    // The root itself must not be a link or junction swapped in before the walk.
    let root_meta = fs::symlink_metadata(root)?;
    if root_meta.file_type().is_symlink() || is_non_symlink_reparse(&root_meta) {
        return Err(GuardError::Link(root.to_path_buf()));
    }

    // Iterative stack: a deeply nested archive must not grow the call stack.
    let mut stack = vec![root.to_path_buf()];
    let mut entries = 0usize;
    let mut bytes = 0u64;

    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            // symlink_metadata (not metadata) so a link is detected rather than followed.
            let meta = fs::symlink_metadata(&path)?;
            let file_type = meta.file_type();

            entries += 1;
            if entries > max_entries {
                return Err(GuardError::TooManyEntries(max_entries));
            }

            if file_type.is_symlink() {
                // Preserve ordinary in-tree relative links; block absolute/escaping ones. The
                // link itself is never recursed into (its target's real entries are walked via
                // their own paths when they live inside the root).
                if !link_target_is_contained(root, &path)? {
                    return Err(GuardError::Link(path));
                }
                continue;
            }
            if is_non_symlink_reparse(&meta) {
                return Err(GuardError::Link(path));
            }
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                bytes = bytes.saturating_add(meta.len());
                if bytes > max_bytes {
                    return Err(GuardError::TooLarge(max_bytes));
                }
            } else {
                return Err(GuardError::SpecialFile(path));
            }
        }
    }

    Ok(TreeStats { entries, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zeidex-archive-guard-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn regular_nested_tree_passes_and_counts() {
        let root = scratch("regular");
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("one.txt"), b"hello").unwrap();
        fs::write(root.join("a/two.txt"), b"world!!").unwrap();
        fs::write(root.join("a/b/three.bin"), [0u8; 10]).unwrap();

        let stats = validate_extracted_tree(&root).unwrap();
        // 3 files + 2 nested directories (a, a/b).
        assert_eq!(stats.entries, 5);
        assert_eq!(stats.bytes, 5 + 7 + 10);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn entry_cap_is_enforced() {
        let root = scratch("entry-cap");
        for i in 0..5 {
            fs::write(root.join(format!("f{i}")), b"x").unwrap();
        }
        let err = validate_limited(&root, 3, MAX_BYTES).unwrap_err();
        assert!(matches!(err, GuardError::TooManyEntries(3)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn byte_cap_is_enforced() {
        let root = scratch("byte-cap");
        fs::write(root.join("big.bin"), [0u8; 64]).unwrap();
        let err = validate_limited(&root, MAX_ENTRIES, 32).unwrap_err();
        assert!(matches!(err, GuardError::TooLarge(32)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn in_tree_relative_symlinks_are_preserved() {
        use std::os::unix::fs::symlink;
        let root = scratch("symlink-ok");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("lib")).unwrap();
        fs::write(root.join("target.txt"), b"ok").unwrap();
        fs::write(root.join("lib/cli.js"), b"// js").unwrap();
        // Same-directory link.
        symlink("target.txt", root.join("link.txt")).unwrap();
        // Versioned software tarballs link bin/* -> ../lib/*; that must stay allowed.
        symlink("../lib/cli.js", root.join("bin/cli")).unwrap();

        let stats = validate_extracted_tree(&root).expect("in-tree links are not an escape");
        // Links are counted as entries but not traversed, so only real files/dirs add bytes.
        assert!(stats.entries >= 6, "{}", stats.entries);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn escaping_relative_symlink_is_rejected() {
        use std::os::unix::fs::symlink;
        let root = scratch("symlink-escape");
        fs::write(root.join("target.txt"), b"ok").unwrap();
        // From the root, `../outside` resolves to a sibling of the extraction root.
        symlink("../zeidex-guard-outside-target", root.join("evil")).unwrap();
        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::Link(_)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn absolute_symlink_is_rejected() {
        use std::os::unix::fs::symlink;
        let root = scratch("symlink-absolute");
        symlink("/etc/passwd", root.join("evil")).unwrap();
        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::Link(_)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_is_a_special_file_and_rejected() {
        use std::os::unix::net::UnixListener;
        let root = scratch("socket");
        let sock = root.join("agent.sock");
        let _listener = UnixListener::bind(&sock).unwrap();
        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::SpecialFile(_)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn windows_directory_junction_is_rejected() {
        let outside = scratch("junction-outside");
        fs::create_dir_all(outside.join("target")).unwrap();
        fs::write(outside.join("target/secret.txt"), b"outside").unwrap();

        let root = scratch("junction-root");
        let link = root.join("linked");
        // Junctions need no elevation, unlike symlinks, so this exercises the
        // FILE_ATTRIBUTE_REPARSE_POINT path on a normal Windows account.
        let created = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(outside.join("target"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !created {
            eprintln!("skipped: cannot create a Windows directory junction in this context");
            let _ = fs::remove_dir_all(&root);
            let _ = fs::remove_dir_all(&outside);
            return;
        }

        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::Link(_)), "{err:?}");

        // Remove the junction itself; never recurse through it into `outside`.
        let _ = fs::remove_dir(&link);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[cfg(windows)]
    #[test]
    fn windows_relative_symlink_is_allowed_but_absolute_is_rejected() {
        use std::os::windows::fs::symlink_file;
        let root = scratch("win-symlink");
        fs::write(root.join("target.txt"), b"ok").unwrap();
        // Creating symlinks on Windows needs Developer Mode or elevation; skip otherwise.
        // The target must be relative: an absolute link is rejected by design.
        if symlink_file("target.txt", root.join("link.txt")).is_err() {
            eprintln!("skipped: cannot create Windows symlink in this context");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        validate_extracted_tree(&root).expect("an in-tree Windows link is contained");

        symlink_file(root.join("target.txt"), root.join("absolute-link.txt")).unwrap();
        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::Link(_)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
