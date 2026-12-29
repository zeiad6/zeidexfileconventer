# OCR Model Management

Status: **not implemented**. Today OCR uses only an external Tesseract binary discovered by
`Tool::Tesseract` (`crates/core/src/tools.rs`). There is no OCR model catalogue, downloader,
installer, integrity check or rollback in the app.

## Current behavior

- The app looks for `tesseract` via `ZEIDEX_TESSERACT`, bundled engine directories, PATH and
  known install locations (`crates/core/src/tools.rs`).
- `crates/core/src/runner.rs` adds `--tessdata-dir` pointing at a bundled `tessdata`
  directory when present, so both `TESSDATA_PREFIX` and explicit options work.
- Missing Tesseract fails the job with an explicit error; no model is downloaded on startup.
- No OCR model data is installed or verified by `app/src-tauri/src/engine_manager.rs` today.

## Requirements for the planned model manager

Model metadata must include: id, display name, version/upstream revision, engine/runtime,
language coverage, license, source URL, expected byte size, SHA-256, hardware notes and
optional/profiles (fast, accurate, specialized).

Operations: list, status (installed/missing/corrupted/outdated/unsupported), install,
cancel/repair/remove/update.

Safety rules:

- Download to a temporary/staging directory; verify expected size and SHA-256 before
  extraction or activation.
- Install atomically; a failed install must not destroy the previous working model.
- Keep a rollback path to the last working model.
- Check available disk space and runtime compatibility before activation.
- Never download models silently; require explicit user consent and document offline
  model-pack installation.
- Pin official URLs and revisions; never invent hashes, signatures, licenses or supported
  languages.
- Validate archive extraction (no path traversal/symlinks/zip bombs) and never run code from a
  downloaded package.

The existing engine manager is the integration point once the OCR runtime architecture is
chosen; until then this document is a specification, not a description of shipped behavior.
