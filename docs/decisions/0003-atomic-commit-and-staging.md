# ADR 0003 — Exclusive staging creation and claim-based commits

Context: staging names are predictable (`.zeidex-<pid>-<counter>`), and the
old code created them with `create_dir_all`/`fs::write` (following planted
files/symlinks), chose directory names with `unique_dir` then renamed
blindly (replacing a rival empty directory), and rolled batch renames back
with bare `fs::rename` ignoring errors (overwriting occupants, hiding
stranded files).

Decision:
- Staging dirs/files are created exclusively (`create_dir` / `create_new`
  O_EXCL loops); the stale sweep only deletes exact-shape names and never
  symlinks.
- Files commit via hard-link/`create_new` claim (`move_no_replace`);
  directories claim the candidate name with `create_dir` first
  (`commit_dir_no_replace`), retrying the next candidate on contention.
- Batch rename moves everything through `move_no_replace`; rollback
  failures are collected and returned with the stranded temp paths.

Residual (documented in code): std has no rename-no-replace for
directories, so a rival empty directory arriving in the claim→rename gap
on Unix can still be replaced. Files are fully atomic. Alternatives
(platform-specific renameat2/linkat) were rejected to keep the core
std-only and portable.
