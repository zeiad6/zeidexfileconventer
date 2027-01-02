# Completeness matrix — target scope (no reference: see BASELINE-AUDIT.md)

Status key: VERIFIED = implementation + tests support the behavior ·
PARTIAL = works with meaningful gaps · MISSING = required behavior absent ·
UNVERIFIED = insufficient evidence here (engine/platform unavailable).
Machine-readable twin: `completeness-matrix.csv` (same rows).

Totals: **22 rows — VERIFIED 10 · PARTIAL 7 · MISSING 1 · UNVERIFIED 4.**

| ID | Tier | Capability | Status | Evidence | Remaining gap |
|---|---|---|---|---|---|
| FMT-01 | T1 | Format registry, categories, drop expansion | VERIFIED | `format.rs` tests; symlink-safe expansion test | Detection is extension-led by design (wheel contract); content sniffing only where noted |
| OPS-01 | T1 | Conversion routing format→ops→plan→runner | VERIFIED | `plan.rs` suite (156+ lib tests), `ops.rs` TOOLS (64 tools) | — |
| AV-01 | T1 | Audio/video convert, trim, compress, cancel | PARTIAL | Real-ffmpeg smoke subset passes; cancel via `JobControl` tests | `normalize`/`bleep` failed on sandbox FFmpeg 4.1 (missing modern filter opts); re-verify with bundled modern FFmpeg |
| IMG-01 | T1 | Image conversion + metadata strip | PARTIAL | ffmpeg-still routes in smoke pass | libvips + ExifTool routes skipped (engines absent) |
| PDF-01 | T1 | PDF merge/split/pages/rotate/OCR-to-text | UNVERIFIED | Plan-level tests only | Ghostscript/qpdf absent in sandbox; run `packaging/smoke.sh` on a full engine install |
| SUB-01 | T1 | Subtitle convert/shift (SRT⇄VTT⇄txt) | VERIFIED | Pure-Rust unit tests (UTF-16, BOM, CRLF, Arabic, hostile timings); CLI round-trip checked byte-for-byte | — |
| ARC-01 | T1 | Archive create/extract (zip/7z/tar layers, split, password) | VERIFIED | Real-7za integration tests assert extracted contents; smoke archive routes pass | — |
| OFF-01 | T2 | Office/ebook conversion (docx/epub/…) | UNVERIFIED | Plan tests | pandoc/LibreOffice absent in sandbox |
| OCR-01 | T2 | OCR (image/PDF, page windows) | PARTIAL | `ocr.rs` unit tests (page windows, TSV/PII) | Tesseract engine absent; real OCR unverified here |
| REN-01 | T1 | Batch rename with patterns | VERIFIED | 3-cycle, directory swap, halfway-failure, rollback-report, dangling-link tests | — |
| DUP-01 | T1 | Duplicate scan + optional move | VERIFIED | Symlink-cycle/external-link tests (unit + CLI); pre-fix 162-phantom-copy repro now reports the true group | — |
| STG-01 | T1 | Staging, atomic commits, stale sweep | VERIFIED | Parallel-commit, planted-symlink, claim/commit, sweep-shape tests | Directory claim→rename gap on Unix documented in code (std limitation) |
| SEC-ARC | T1 | Archive guard + pre-extraction listing preflight | VERIFIED | Parser unit tests (bombs, escapes, unknown sizes); real-7za hostile/normal integration | — |
| DL-01 | T1 | Browser-drag URL download | PARTIAL | `download_policy` unit tests (IP classes, URL/redirect policy); header-parser tests | Tauri crate not compiled in sandbox (crates.io blocked); needs CI compile + live redirect fixture |
| ENG-01 | T1 | On-demand engine installer | PARTIAL | Manifest audit 50/50 pinned; swap/backup tests exist; pinning gate + capped `raw.gz` added | Tauri compile blocked here; live download/install unverified here |
| UPD-01 | T1 | Update manifest + SHA-256 verification | VERIFIED | `update_manifest` tests; CLI labels checksum-only honestly | — |
| UPD-02 | T1 | Authenticated (Ed25519) desktop updates | MISSING | `ed25519.rs` standalone verifier exists + tested | **External blocker:** no release signing key, canonical payload, or signatures exist to verify against. Never fabricated. |
| UI-01 | T2 | Frontend + Tauri IPC, jobs lifecycle | PARTIAL | `tsc` strict clean; 74 Vitest pass; command-name audit frontend↔backend exact match (47/47) | Native window/drag/hook behavior unverified in sandbox (no display, no Tauri build) |
| LOC-01 | T3 | LocalDrop encrypted LAN transfer | UNVERIFIED | Separate workspace exists (`crates/localdrop`) | crates.io unreachable in sandbox → tests BLOCKED |
| AND-01 | T3 | Android app (Kotlin submodule) | UNVERIFIED | Submodule pinned in `.gitmodules` | Submodule uninitialized here; pointer not modified |
| PKG-01 | T2 | Packaging (AppImage/NSIS/DMG, checksums) | PARTIAL | `smoke.sh` executed (55/2/27); checksum scripts reviewed | Bundle builds not run here; CI jobs exist per `docs/CI.md` |
| CLI-01 | T2 | CLI (`zeidex-convert`) | VERIFIED | Workspace tests; manual convert/extract/duplicates runs | — |

## Rust-conversion disposition (summary; detail in docs/PORTING-NOTES.md)

All application-owned conversion/planning/execution logic is Rust
(`crates/core` zero-dependency, `crates/cli`). Non-Rust product surface:
React/TS frontend (Tauri webview — framework-mandated), Kotlin Android
submodule (separate app), packaging shell/PowerShell scripts (build-time
only, never invoked by the shipped binary), and third-party engine binaries
invoked as subprocesses. The result is therefore **not** "100% Rust" and is
not described as such; it is Rust-core with a webview UI and external engines.
