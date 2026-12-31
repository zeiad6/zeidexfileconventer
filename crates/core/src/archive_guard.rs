//! Defense-in-depth validation for archive trees produced by external extractors.
//!
//! 7-Zip already refuses classic path traversal (`../`, absolute names). This module checks
//! what an extractor can still preserve or fail to bound: symbolic links, special files
//! (FIFOs, sockets, devices), entry count and uncompressed size. It walks the staged output
//! *before* the runner renames it into the user-visible folder, so a hostile archive can never
//! commit a link that points outside the extraction directory.
//!
//! The checks are std-only and operate on the extracted tree, which keeps them testable
//! without the external engine.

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
            GuardError::Link(p) => write!(f, "archive contains a symbolic link: {}", p.display()),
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

/// Same walk with caller-chosen budgets, so tests can exercise the caps without creating
/// hundreds of thousands of files.
pub fn validate_limited(root: &Path, max_entries: usize, max_bytes: u64) -> Result<TreeStats, GuardError> {
    // The root itself must not be a link swapped in before the walk.
    let root_meta = fs::symlink_metadata(root)?;
    if root_meta.file_type().is_symlink() {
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
    fn symlink_inside_tree_is_rejected_without_following() {
        use std::os::unix::fs::symlink;
        let root = scratch("symlink");
        fs::write(root.join("target.txt"), b"ok").unwrap();
        // An in-tree relative link is still rejected: links are never committed.
        symlink("target.txt", root.join("link.txt")).unwrap();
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
    fn windows_symlink_is_rejected_when_privilege_allows_creation() {
        use std::os::windows::fs::symlink_file;
        let root = scratch("win-symlink");
        fs::write(root.join("target.txt"), b"ok").unwrap();
        // Creating symlinks on Windows needs Developer Mode or elevation; skip otherwise.
        if symlink_file(root.join("target.txt"), root.join("link.txt")).is_err() {
            eprintln!("skipped: cannot create Windows symlink in this context");
            let _ = fs::remove_dir_all(&root);
            return;
        }
        let err = validate_extracted_tree(&root).unwrap_err();
        assert!(matches!(err, GuardError::Link(_)), "{err:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
