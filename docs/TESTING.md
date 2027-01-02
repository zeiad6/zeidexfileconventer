# Testing

Commands below are the repository's own (see `.github/workflows/build.yml`).
Status column = result in the 2027-01-02 sandbox pass (Linux x86_64,
Rust 1.99.0 bootstrapped via npm `@toolchain-bin`, Node 22). Anything marked
BLOCKED failed for environment reasons stated there — not code reasons.

## Rust core + CLI (root workspace, zero registry deps — builds offline)

```sh
cargo fmt --all --check                                  # PASS
cargo clippy --workspace --all-targets -- -D warnings    # PASS
cargo test --workspace                                   # PASS (176 tests incl. doc-tests=0)
CARGO_NET_OFFLINE=true cargo test --workspace --locked   # offline/locked reproducibility
```

Engine-dependent tests skip cleanly when an engine is absent and run for
real when present (`frames_and_waveforms_with_real_engines`,
`crates/core/tests/extract_safety.rs`). With real FFmpeg/7za on PATH the
suite passes with those tests actually executing conversions/extractions
and asserting extracted **contents**, UTF-16/Arabic subtitle text, and
staging/commit behavior — not just exit codes.

## Real-engine smoke

```sh
cargo build -p zeidex-cli
bash packaging/smoke.sh target/debug/zeidex-convert
```

2027-01-02 sandbox run (FFmpeg 4.1-era static, p7zip 16.02 from npm):
**55 passed / 2 failed / 27 skipped**. The 2 failures (`normalize`,
`bleep`) are the ancient FFmpeg missing modern filter options
(`amix normalize=0`); they are engine-age limits. Skips are missing engines
(libvips, Ghostscript, qpdf, pandoc, ExifTool, qrencode/zbarimg).
Content spot-checks beyond the script: ffprobe confirms VP9/Opus/WebM
streams for mp4→webm; Arabic BOM+CRLF SRT→VTT preserves text/timestamps
exactly; zip/tgz round-trips assert extracted file contents.

## Frontend (`app/`)

```sh
npm ci            # PASS
npx tsc --noEmit  # PASS (strict, no new `any` in src/)
npm test          # PASS (74 tests, 6 files)
npm run build     # PASS
npm audit --omit=dev --audit-level=high   # PASS (0 vulnerabilities)
```

The Vitest harness (`app/test/harness.tsx`) fakes the Tauri bridge; it
proves frontend behavior and IPC argument shapes, not native windows.
Frontend↔backend command names were audited 47/47 by extraction.

## Tauri backend / LocalDrop / Android — BLOCKED in sandbox

```sh
cargo check  --manifest-path app/src-tauri/Cargo.toml        # BLOCKED: crates.io TLS unreachable
cargo clippy --manifest-path app/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test   --manifest-path app/src-tauri/Cargo.toml
cargo test   --manifest-path crates/localdrop/Cargo.toml     # BLOCKED: same
cd android && ./gradlew :app:testDebugUnitTest :app:lintDebug   # BLOCKED: submodule uninitialized, no SDK
```

Edited Tauri files (`lib.rs`, `engine_manager.rs`) are `rustfmt`-clean;
CI (Linux job in `build.yml`) is the compile evidence for them. Do not
treat this sandbox pass as Tauri/LocalDrop/Android verification.

## Security regression suites (deterministic, temp-dir only)

- `crates/core/src/rename.rs` tests — cycles, directory swaps, halfway
  failure, rollback never overwrites + stranded-path reporting, dangling
  symlinks.
- `crates/core/src/runner.rs` tests — symlink-cycle duplicate scans,
  planted-symlink staging refusal, directory-claim commits, sweep shape.
- `crates/core/src/archive_guard.rs` tests — listing bombs/escapes/unknown
  sizes; tree validation incl. escaping/absolute links and sockets.
- `crates/core/src/download_policy.rs` tests — IP classification (incl.
  `169.254.169.254`, v4-mapped, shorthand), URL validation, redirect
  resolution/downgrade refusal. No network is touched by these tests.
- `crates/core/tests/extract_safety.rs` — hostile zip through the real
  `runner::run` must not write outside the output folder; a normal zip
  extracts with asserted contents.

## Not performed

- `cargo audit` (tool not installed; npm audit performed instead).
- Windows/macOS runtime verification (compilation-only claims at best;
  see `docs/CI.md` for what each CI job proves).
- Bundle/installer builds (AppImage/NSIS/DMG) — CI jobs exist; not run here.
- Fuzzing/property testing beyond the hostile-input unit tests above:
  subtitle timestamps, archive listings, and download URLs are the natural
  first targets if this is added later.
