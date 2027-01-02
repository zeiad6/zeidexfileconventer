//! Batch rename with patterns: `{name}`, `{n}`, `{n:3}`, `{ext}`, `{date}`, `{parent}`.
//! Renames happen in place, so every target is checked before anything moves.

use crate::format::stem_of;
use crate::{Error, Result};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Civil date (UTC) for a Unix timestamp, without a date library (Howard Hinnant's algorithm).
pub fn ymd(secs: i64) -> (i64, u32, u32) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn modified(p: &Path) -> String {
    let secs = fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    let (y, m, d) = ymd(secs);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Expands `pattern` for the `index`-th file (counting from `start`).
pub fn expand(pattern: &str, path: &Path, index: usize, start: usize) -> Result<String> {
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}').ok_or_else(|| Error::BadOption(format!("unclosed {{ in {pattern}")))? + open;
        let token = &rest[open + 1..close];
        let n = start + index;
        out += &match token.split_once(':') {
            Some(("n", w)) => {
                let w: usize = w.parse().map_err(|_| Error::BadOption(format!("{{{token}}}")))?;
                format!("{n:0w$}")
            }
            None if token == "n" => n.to_string(),
            None if token == "name" => stem_of(path),
            None if token == "ext" => ext.clone(),
            None if token == "date" => modified(path),
            None if token == "parent" => {
                path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            }
            _ => return Err(Error::BadOption(format!("unknown token {{{token}}}"))),
        };
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    if out.is_empty() || out.contains(['/', '\\']) || out == "." || out == ".." {
        return Err(Error::BadOption(format!("pattern gives an invalid name: {out:?}")));
    }
    // Keep the extension unless the pattern placed {ext} itself.
    if !pattern.contains("{ext}") && !ext.is_empty() {
        out = format!("{out}.{ext}");
    }
    Ok(out)
}

/// New paths for `paths`, validated: no duplicates, no overwriting files outside the set.
pub fn plan(paths: &[PathBuf], pattern: &str, start: usize) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut seen = HashSet::new();
    let sources: HashSet<&PathBuf> = paths.iter().collect();
    let mut out = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let new = p.with_file_name(expand(pattern, p, i, start)?);
        if !seen.insert(new.clone()) {
            return Err(Error::BadOption(format!("two files would be named {}", new.display())));
        }
        // `symlink_metadata`, not `exists`: a dangling symlink at the target name has
        // `exists() == false` (it follows the link) yet is very much in the way.
        if fs::symlink_metadata(&new).is_ok() && !sources.contains(&new) {
            return Err(Error::BadOption(format!("{} already exists", new.display())));
        }
        out.push((p.clone(), new));
    }
    Ok(out)
}

/// A temporary name beside `old` that nothing currently occupies — including a dangling
/// symlink, which `Path::exists` would miss. The batch stamp makes collisions between two
/// concurrent batches unlikely; the explicit check covers a planted file at the
/// predictable name (which the old code renamed *onto*, destroying it) and the caller
/// still moves with `move_no_replace`, so even losing the check-then-move race cannot
/// overwrite anything.
fn temp_name(old: &Path, stamp: u128, i: usize, taken_names: &HashSet<PathBuf>) -> PathBuf {
    let mut attempt = 0u32;
    loop {
        let name = if attempt == 0 {
            format!(".zeidex-rename-{stamp}-{i}")
        } else {
            format!(".zeidex-rename-{stamp}-{i}-{attempt}")
        };
        let cand = old.with_file_name(name);
        attempt += 1;
        if !taken_names.contains(&cand) && fs::symlink_metadata(&cand).is_err() {
            return cand;
        }
    }
}

/// Temp names for a whole batch, pairwise distinct and free right now.
fn temp_names(plan: &[(PathBuf, PathBuf)]) -> Vec<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let mut used = HashSet::new();
    plan.iter()
        .enumerate()
        .map(|(i, (old, _))| {
            let t = temp_name(old, stamp, i, &used);
            used.insert(t.clone());
            t
        })
        .collect()
}

/// Moves every `(from, to)` pair without ever replacing what is at `to`, collecting the
/// moves that could not be made (the file stays at `from`). Rollback used to be a bare
/// `fs::rename` with errors discarded: it overwrote a file that had appeared at the
/// original name after the preview, and when the rollback itself failed the user was
/// never told their files were stranded at temporary names.
fn rollback(moves: &[(PathBuf, PathBuf)]) -> Vec<(PathBuf, PathBuf, std::io::Error)> {
    let mut stuck = Vec::new();
    for (from, to) in moves {
        if from == to {
            continue;
        }
        if let Err(e) = crate::runner::move_no_replace(from, to) {
            stuck.push((from.clone(), to.clone(), e));
        }
    }
    stuck
}

/// The error to report for a failed batch: the original failure, plus — when rollback could
/// not restore everything — exactly where each stranded file now lives, so recovery is a
/// manual rename instead of a loss.
fn apply_error(original: Error, stuck: &[(PathBuf, PathBuf, std::io::Error)], plan_len: usize) -> Error {
    if stuck.is_empty() {
        return original;
    }
    let detail: Vec<String> =
        stuck.iter().map(|(at, was, e)| format!("{} (should be {}): {e}", at.display(), was.display())).collect();
    Error::BadOption(format!(
        "{original}; the batch was rolled back incompletely — {} of {plan_len} file(s) could not be \
         restored to their original names and remain at temporary names: {} \
         Nothing was overwritten; rename them back manually to recover.",
        stuck.len(),
        detail.join("; ")
    ))
}

/// Applies `plan` safely even when names swap (a→b, b→a): move everything to temporary
/// names first, then to the final names. A file that appeared under a new name after the
/// preview is never replaced: the whole batch is rolled back to the original names instead.
/// Every move — out to the temporary names, in to the final names, and back during rollback
/// — goes through `move_no_replace`, so no file that exists at any moment can be overwritten
/// by the batch; a rollback that cannot restore a file reports where it remains.
pub fn apply(plan: &[(PathBuf, PathBuf)]) -> Result<()> {
    let temps = temp_names(plan);
    for (i, ((old, _), tmp)) in plan.iter().zip(&temps).enumerate() {
        if let Err(e) = crate::runner::move_no_replace(old, tmp) {
            let back: Vec<(PathBuf, PathBuf)> =
                plan.iter().zip(&temps).take(i).map(|((old, _), tmp)| (tmp.clone(), old.clone())).collect();
            let stuck = rollback(&back);
            return Err(apply_error(e.into(), &stuck, plan.len()));
        }
    }
    for (i, ((_, new), tmp)) in plan.iter().zip(&temps).enumerate() {
        if let Err(e) = crate::runner::move_no_replace(tmp, new) {
            // Undo: renamed files go back from their new name, the rest from their temp name.
            let back: Vec<(PathBuf, PathBuf)> = plan
                .iter()
                .zip(&temps)
                .enumerate()
                .map(|(j, ((old, new), tmp))| (if j < i { new.clone() } else { tmp.clone() }, old.clone()))
                .collect();
            let stuck = rollback(&back);
            let original = if e.kind() == std::io::ErrorKind::AlreadyExists {
                Error::BadOption(format!("{} already exists; nothing was renamed", new.display()))
            } else {
                e.into()
            };
            return Err(apply_error(original, &stuck, plan.len()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(ymd(951_782_400), (2000, 2, 29));
        assert_eq!(ymd(1_792_540_800), (2026, 10, 21));
    }

    #[test]
    fn patterns_and_swaps() {
        let d = std::env::temp_dir().join(format!("zeidex-rename-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.jpg"), d.join("b.jpg"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        assert_eq!(expand("trip-{n:3}", &a, 0, 1).unwrap(), "trip-001.jpg");
        assert_eq!(expand("{name}_{n}.{ext}", &a, 4, 1).unwrap(), "a_5.jpg");
        assert!(expand("{nope}", &a, 0, 1).is_err());
        assert!(expand("../x", &a, 0, 1).is_err());
        assert!(plan(&[a.clone(), b.clone()], "same", 1).is_err(), "duplicate names refused");
        // swap names through temporaries
        let p = vec![(a.clone(), b.clone()), (b.clone(), a.clone())];
        apply(&p).unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "B");
        fs::write(d.join("taken.jpg"), "").unwrap();
        assert!(plan(std::slice::from_ref(&a), "taken", 1).is_err(), "never overwrites other files");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_created_after_the_preview_is_not_replaced() {
        let d = std::env::temp_dir().join(format!("zeidex-rename-late-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        let p = plan(&[a.clone(), b.clone()], "x-{n}", 1).unwrap();
        // Something else claims the second new name between preview and apply.
        fs::write(d.join("x-2.txt"), "intruder").unwrap();
        assert!(apply(&p).is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "A", "rolled back");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B", "rolled back");
        assert_eq!(fs::read_to_string(d.join("x-2.txt")).unwrap(), "intruder");
        assert!(!d.join("x-1.txt").exists());
        let names = fs::read_dir(&d).unwrap().count();
        assert_eq!(names, 3, "no temporary name is left behind");
        fs::remove_dir_all(&d).unwrap();
    }

    fn fresh_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("zeidex-rename-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_three_file_cycle_rotates() {
        let d = fresh_dir("cycle");
        let (a, b, c) = (d.join("a.txt"), d.join("b.txt"), d.join("c.txt"));
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::write(&c, "C").unwrap();
        // a -> b -> c -> a: every destination is another source's name.
        apply(&[(a.clone(), b.clone()), (b.clone(), c.clone()), (c.clone(), a.clone())]).unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "C");
        assert_eq!(fs::read_to_string(&b).unwrap(), "A");
        assert_eq!(fs::read_to_string(&c).unwrap(), "B");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn directories_rename_too() {
        // Directories cannot be hard-linked; the move must fall back to a rename instead of
        // failing halfway (and rolling the batch back) as it used to.
        let d = fresh_dir("dirswap");
        let (x, y) = (d.join("x"), d.join("y"));
        fs::create_dir_all(x.join("inner")).unwrap();
        fs::create_dir_all(&y).unwrap();
        fs::write(x.join("inner/f.txt"), "deep").unwrap();
        apply(&[(x.clone(), y.clone()), (y.clone(), x.clone())]).unwrap();
        assert_eq!(fs::read_to_string(x.join("f.txt")).unwrap_err().kind(), std::io::ErrorKind::NotFound);
        assert_eq!(fs::read_to_string(y.join("inner/f.txt")).unwrap(), "deep");
        assert!(x.is_dir());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failure_halfway_restores_the_files_already_moved() {
        let d = fresh_dir("halfway");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        fs::write(&a, "A").unwrap();
        // b never existed: the second temp move fails after the first succeeded.
        let p = vec![(a.clone(), d.join("x.txt")), (b.clone(), d.join("y.txt"))];
        assert!(apply(&p).is_err());
        assert_eq!(fs::read_to_string(&a).unwrap(), "A", "first file restored to its original name");
        let left = fs::read_dir(&d).unwrap().count();
        assert_eq!(left, 1, "no temporary name is left behind");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn rollback_never_overwrites_the_occupant_and_reports_where_files_stay() {
        let d = fresh_dir("rollback");
        let (tmp, orig) = (d.join(".zeidex-rename-x"), d.join("orig.txt"));
        fs::write(&tmp, "mine").unwrap();
        // Something else claimed the original name while the batch was running. The old
        // rollback (`fs::rename` + ignored errors) destroyed that file silently.
        fs::write(&orig, "intruder").unwrap();
        let stuck = rollback(&[(tmp.clone(), orig.clone())]);
        assert_eq!(stuck.len(), 1, "the blocked restore is reported, not hidden");
        assert_eq!(stuck[0].0, tmp);
        assert_eq!(stuck[0].1, orig);
        assert_eq!(fs::read_to_string(&orig).unwrap(), "intruder", "the occupant survives");
        assert_eq!(fs::read_to_string(&tmp).unwrap(), "mine", "the file stays recoverable at its temp name");
        // ...and the batch error names the stranded temp path for manual recovery.
        let msg = apply_error(Error::BadOption("collision".into()), &stuck, 2).to_string();
        assert!(msg.contains(".zeidex-rename-x"), "{msg}");
        assert!(msg.contains("orig.txt"), "{msg}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn temp_names_skip_names_that_are_already_taken() {
        let d = fresh_dir("temps");
        let old = d.join("a.txt");
        fs::write(&old, "A").unwrap();
        fs::write(d.join(".zeidex-rename-42-0"), "planted").unwrap();
        let t = temp_name(&old, 42, 0, &HashSet::new());
        assert_ne!(t, d.join(".zeidex-rename-42-0"), "a planted file at the predictable temp name is avoided");
        // The planted file is untouched and a rename through this temp name works.
        assert_eq!(fs::read_to_string(d.join(".zeidex-rename-42-0")).unwrap(), "planted");
        apply(&[(old.clone(), d.join("b.txt"))]).unwrap();
        assert_eq!(fs::read_to_string(d.join("b.txt")).unwrap(), "A");
        assert_eq!(fs::read_to_string(d.join(".zeidex-rename-42-0")).unwrap(), "planted");
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlinks_block_the_target_and_survive_as_sources() {
        use std::os::unix::fs::symlink;
        let d = fresh_dir("links");
        let a = d.join("a.txt");
        fs::write(&a, "A").unwrap();
        // A dangling symlink at the target name: `exists()` says false, plan must still refuse.
        symlink("no-such-target", d.join("taken.txt")).unwrap();
        assert!(plan(std::slice::from_ref(&a), "taken", 1).is_err(), "a dangling symlink counts as taken");
        // A symlink source renames as a symlink (the link itself moves, not its target).
        let link = d.join("link.txt");
        symlink("a.txt", &link).unwrap();
        apply(&[(link.clone(), d.join("moved.txt"))]).unwrap();
        let moved = d.join("moved.txt");
        assert!(fs::symlink_metadata(&moved).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_link(&moved).unwrap(), PathBuf::from("a.txt"));
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        fs::remove_dir_all(&d).unwrap();
    }
}
