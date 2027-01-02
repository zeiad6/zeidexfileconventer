# Baseline audit — 2027-01-02 pass

Evidence record for the audit/repair pass on `zeiad6/zeidexfileconventer`.
Starting point: branch `arena/b00c560a-zeidexfileconventer` from `739b48d`
(`fix(deps): update zbus to 5.19.3 for RUSTSEC-2026-0752`), clean tree.
The sandbox checkout is shallow (1 commit), so git-history evidence is limited
to that; the remote is only `origin`.

## Environment actually available

| Item | Observed |
|---|---|
| OS/arch | Debian 12 (bookworm), x86_64, sandbox (no root, no `apt` writes) |
| Rust | **not preinstalled** (`rustc`/`cargo` absent, `static.rust-lang.org` unreachable). Bootstrapped 1.99.0 from npm `@toolchain-bin/*` packages into `/tmp` (registry.npmjs.org is reachable). This is a sandbox-only bootstrap, not a project change. |
| Node / npm | v22.22.3 / 10.9.8 (`npm ci` works, registry reachable) |
| Python | 3.11.2 (no Pillow) |
| curl | 7.88.1 (used by the app's download paths; `--resolve` syntax verified by hand) |
| crates.io | **unreachable** (TLS reset) → LocalDrop and Tauri workspaces cannot fetch dependencies here |
| Android | submodule uninitialized/empty, no SDK → Android checks BLOCKED |
| Engines (preinstalled) | none. For verification only, real binaries were fetched via npm into `/tmp`: FFmpeg `N-47683-g0e8eb07980-static` (4.1-era), ffprobe 5.2-static, p7zip `7za` 16.02. Older than the bundled engines; two smoke failures trace to that age, not to app code (see below). |

Baseline (before edits): root `cargo fmt --check` PASS, `cargo clippy -D warnings`
PASS, `cargo test --workspace` PASS (158 tests), frontend `tsc` PASS,
`npm test` PASS (74), `npm run build` PASS, `npm audit --omit=dev` 0.
LocalDrop/Tauri/Android baseline: BLOCKED by environment (above), not by code.

## Reference / original project discovery

Searched: README (EN/AR), `docs/`, `AGENTS.md`, `CONTRIBUTING.md`, Cargo/npm
manifests, packaging scripts, CI workflows, git remotes/log.
No upstream, original, port-of, or fork relationship is claimed anywhere;
every "upstream" hit concerns third-party dependencies (zbus, OCR model
vendors, engine vendors). The project presents as an original Rust codebase
(core/cli zero-dependency Rust, Tauri shell, React frontend, Kotlin Android
submodule).

**REFERENCE: NONE-FOUND** (within the evidence available; history is shallow).
Reference parity is therefore **NOT VERIFIABLE** and is not claimed. The
target's own tests, docs, and observed behavior are the specification used.

## Language / runtime inventory (tracked files, 176)

Rust 42 files (core, cli, localdrop, tauri backend) · TSX 22 + TS 8 (frontend)
· shell 7 + ps1 2 (packaging/CI) · Python 5 (demo/docs tooling, not shipped
runtime) · JSON/TOML/YAML manifests · CSS/SVG/PNG assets · Kotlin Android app
in the uninitialized submodule. Dispositions per component: see
`docs/PORTING-NOTES.md`.

## Findings A–H: reproduced verdicts and fixes

| Lead | Verdict (reproduced) | Fix | Regression evidence |
|---|---|---|---|
| A. Batch rename rollback (`crates/core/src/rename.rs`) | **CONFIRMED.** Rollback used bare `fs::rename` with errors discarded: a file created at an original name after preview would be overwritten; a failed rollback stranded files at temp names silently. Temp names were predictable and unchecked (a planted file would be renamed onto). `plan()` used `Path::exists`, missing dangling symlinks. Directories failed `move_no_replace`'s hard link. | All moves (out/in/rollback) go through `runner::move_no_replace`; rollback failures are collected and reported with the stranded temp paths; temp names skip occupied names; `plan()` checks `symlink_metadata`; directory sources rename explicitly. | `rename.rs` tests: 3-cycle, directory swap, halfway failure, rollback-never-overwrites + report content, temp collisions, dangling symlink, symlink source. |
| B. Duplicate scanning (`runner::duplicates`) | **CONFIRMED by execution.** With a symlink cycle + external link + file link, the CLI reported **162 phantom copies** and traversed outside the selection; with move enabled it would move outside files. | Walk real directories/files only (`symlink_metadata`); links inside a selection are never followed or moved; an explicitly-selected top-level link is walked once / reported but never moved; unreadable entries skipped, skipped-link count reported. Same policy for nested links in `format::expand_dropped_paths`. | `runner` + `format` symlink tests; CLI re-run now reports the true 2-copy group and "3 symbolic link(s) … were not followed". |
| C. Output directory commits (`commit_output_dir`, `unique_dir`+rename) | **CONFIRMED (code).** Name chosen, then blind `fs::rename`: a rival empty directory created in between was silently replaced on Unix. Also hit by `actions::move_to` for folders. | `commit_dir_no_replace`: claim each candidate with `create_dir` (fails if anything has the name), exchange the empty claim for the staged tree, retry next candidate when the name is taken. std has no rename-no-replace for directories; the residual claim→rename gap is documented in code. Files keep the atomic hard-link/`create_new` claim. | `runner::committing_a_directory_never_replaces_the_occupant`; `move_no_replace` directory branch. |
| D. Staging safety (`staging_path`, `write_new`, sweep) | **CONFIRMED (code).** Predictable `.zeidex-<pid>-<n>` names; `create_dir_all`/`fs::write`/`fs::copy` followed planted files/symlinks; the stale sweep deleted by mere prefix and followed links via entry metadata. | `create_staging_dir` (`create_dir`) and `create_staging_file` (`create_new`) used by job scratch, `write_new`, cross-drive copy, and shred's hidden rename (free-name loop). Sweep requires the exact own-name shape (`is_staging_name`) and never touches symlinks. | Planted-symlink tests for staging file/dir and sweep foreign-name/link cases. |
| E. Browser drag downloads (`download_dragged_url_blocking`) | **CONFIRMED (code).** `curl -fsSL` followed redirects to any http/https destination incl. loopback/private (SSRF-by-drag); stderr piped but never drained (deadlock vs chatty curl); credential URLs accepted. | New std-only `core::download_policy`: http/https only, no credentials, localhost + non-public IP literals refused (incl. numeric shorthand `127.1`), domains resolved with *every* answer required public and pinned via `curl --resolve` (anti-rebinding), manual hop-by-hop redirects (≤5, https→http downgrade refused, `--noproxy '*'`), stderr drained on a thread, 512 MiB cap and 600 s deadline kept, temp files exclusively created and cleaned up. Frontend now surfaces failures via `runError` instead of `console.warn`. | `download_policy` unit tests (classification, URL validation, redirect resolution); Tauri header-parser tests. **Not compiled here** (crates.io blocked) — file is rustfmt-clean; curl `--resolve` syntax hand-verified against local servers. |
| F. Archive extraction limits (`archive_guard`, planner/runner) | **CONFIRMED.** Budgets (200k entries / 16 GiB) were only checked *after* extraction; a bomb filled the disk first. | `Step::ArchivePreflight` parses `7z l -slt` **before** extraction, once per layer (`.tar.gz` outer bounds the tar, inner bounds the files): entry/path/link containment, declared sizes summed against the same budgets, listing with unknown sizes refused. Post-extraction tree validation kept as defense-in-depth. | `archive_guard` listing-parser tests; real-7za integration (hostile zip refused, normal zip extracts with content asserts, layered tgz round-trip). Real-engine smoke caught and fixed an empty-link-field false positive. |
| G. Update trust (`update.rs`, `ed25519.rs`, manifest) | **CONFIRMED as documented.** Bundled manifest carries no `signature`/`signing_key_id` on any package; the parser validates shape/checksums only; CLI prints any signature field as "informational, not verified"; `ed25519::verify` exists standalone and is called by no production path. README/AUDIT labels already say checksum-only. | No behavior change (inventing a key/payload would be fabrication). Authenticated desktop updates remain an explicit external dependency: a real release signing key, a canonical signed payload, and signatures in the manifest. Documented in `docs/SECURITY.md` and the matrix (UPD-02 MISSING). | Existing `update_manifest` tests + CLI labeling; manifest audit (5 desktop packages + APK, all unsigned). |
| H. Engine installation (`engine_manager.rs`, `engines.json`, fetch scripts) | **MOSTLY SOUND, hardened.** Manifest audit: 50 entries, all HTTPS + 64-hex SHA-256 + positive size. Verified flow: size+SHA-256 checked after download and again pre-extraction, member-path/verbose-link pre-lists, staged extraction, post-tree validation, swap-with-backup (working engine preserved on failure). Gaps: runtime accepted a degraded spec (size 0 = unbounded) if the manifest were edited badly; `raw.gz` decompressed with no byte cap during extraction. | `spec_is_fully_pinned` gate in `download_spec`; `raw.gz` now streams through a capped writer (same 6 GiB budget, enforced during extraction) with drained stderr and empty-output refusal. | Manifest audit script run; new `spec_is_fully_pinned` unit test. Tauri compile BLOCKED here (crates.io), rustfmt-clean. |

## Conversion-correctness spot checks (actual output content)

- Video: `clip.mp4 → clip.webm` probed with ffprobe: VP9 640×360 + Opus, `format_name=matroska,webm` (not just extension).
- Subtitles: Arabic SRT with UTF-8 BOM + CRLF → VTT preserves text and timestamps exactly (`00:00:01.000 --> 00:00:02.500`, `مرحبا بالعالم`); pure-Rust unit tests cover UTF-16 LE/BE, hostile timings.
- Archives: zip/tgz create→extract round-trip asserts extracted file contents; hostile zip cannot escape (integration test with real 7za).
- `packaging/smoke.sh` with real engines: **55 passed, 2 failed, 27 skipped**. Both failures (`normalize`, `bleep`) are the sandbox's 2018 FFmpeg lacking modern filter options (`amix normalize=0`, loudnorm channel layout) — engine-age limits, recorded as such, not app defects. Skips are missing engines (libvips, Ghostscript, qpdf, pandoc, exiftool, qrencode/zbarimg).

## Environment-blocked verification (not code failures)

- LocalDrop workspace tests: crates.io TLS unreachable → BLOCKED.
- Tauri backend `cargo check/clippy/test`: same → BLOCKED (edited files are rustfmt-clean and use only already-imported APIs; CI must confirm).
- Android: submodule uninitialized + no SDK → BLOCKED.
- `cargo audit`: not installed → NOT PERFORMED (npm audit: 0 vulnerabilities).
