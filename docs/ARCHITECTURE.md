# Architecture

Zeidex Convert is a Rust-core file converter with three shells around one
engine: a CLI (`crates/cli`), a Tauri 2 desktop app (`app/src-tauri` + React
frontend in `app/src`), and an encrypted LAN sender (`crates/localdrop`,
separate workspace). The Android app is a separate Kotlin codebase in the
`android` submodule.

## Boundaries

- **`crates/core` (zeidex-core)** — zero external dependencies, std-only,
  fully offline. Owns the format registry (`format.rs`: extension/categories,
  drop expansion), the operation catalog (`ops.rs`: 64 tools, option parsing),
  planning (`plan.rs`: `Op → Plan{steps, output, name}`), execution
  (`runner.rs`: probes, engine invocation, pause/resume/cancel via
  `JobControl`, atomic commits), and every pure-Rust helper (subtitles, ICO,
  JPEG→PDF, dehaze, motion extraction, OCR page logic, SHA-256, Ed25519
  verifier, update-manifest parser, download destination policy).
- **Engines are subprocesses**, located by `tools.rs` (PATH, bundle dirs next
  to the executable, user engine dir). Conversions the app cannot do itself
  (FFmpeg, libvips, 7-Zip, Ghostscript, qpdf, pandoc, Tesseract, ExifTool,
  whisper, rembg, …) are planned as argument-vector commands — never shell
  strings — and missing engines surface as named errors, never fake success.
- **`app/src-tauri`** — windows/tray/hooks/IPC and the on-demand engine
  downloader (`engine_manager.rs`). All file work delegates to zeidex-core;
  IPC goes through `app/src/lib/api.ts`. Downloads shell out to the OS `curl`
  (no networking crate in the core, preserving the offline guarantee that
  `crates/core/tests/offline.rs` enforces).
- **Workspaces are separate on purpose**: root (`core`+`cli`, zero deps,
  builds offline), `crates/localdrop` (needs `ring`), `app/src-tauri`
  (Tauri). Root tests do not cover the other two; CI runs each explicitly.

## Data-integrity model (runner)

1. Work happens in a per-job staging directory **beside the output**
   (`.zeidex-<pid>-<n>`, created exclusively), so the final placement is a
   same-filesystem rename/link, never a cross-device copy.
2. Commits never replace: files via hard-link claim with `create_new`
   fallback (`move_no_replace`), directories via `create_dir` name claim
   (`commit_dir_no_replace`). Collisions take the next `name 2.ext`.
3. Archive extraction is **preflighted** from the `7z l -slt` listing
   (entry/byte budgets, path and link containment) per layer, then the
   extracted tree is re-validated before it is renamed into place
   (`archive_guard.rs`).
4. Batch rename moves everything to temp names first, then to finals, all
   through `move_no_replace`; rollback failures are reported with the
   stranded paths instead of being swallowed (`rename.rs`).
5. Recursive scans (duplicates, drop expansion) never follow symlinks found
   inside a selection; explicitly selected links are handled once and never
   moved through.

## Trust model

- Conversions are offline; the only network paths are user-initiated:
  engine/model downloads (HTTPS-only, `--proto =https`, pinned URL + size +
  SHA-256 in `packaging/engines.json`, verified twice, staged swap with
  backup) and browser-drag URL downloads (destination policy in
  `core::download_policy`, addresses pinned with `curl --resolve`).
- Updates are **checksum-only** by deliberate, documented design: the
  manifest parser validates shape and SHA-256; no Ed25519 publisher
  verification is wired into desktop updates because no release signing key
  or signed payload exists yet. See `docs/SECURITY.md`.

## Decisions

Short ADRs live in `docs/decisions/` (download policy, archive preflight,
atomic commit/staging). Dependency additions require the same evidence bar:
the core has stayed at zero dependencies through every round so far.
