# AGENTS.md

Project memory for agents working in this repository. Facts below are checked against the
code; when a command changes, update this file in the same commit.

## What this is

Zeidex Convert — a cross-platform file converter: a Tauri v2 desktop app (React + TypeScript
front end, Rust back end) plus a headless CLI. Documents, ebooks, images, audio, video and PDFs
are routed to external engines (FFmpeg, libvips, Ghostscript, qpdf, Pandoc, LibreOffice,
Calibre, Tesseract, whisper.cpp, Real-ESRGAN, ZBar, qrencode, ExifTool, rhwp).

## Layout

| Path | What lives there |
|------|------------------|
| `crates/core` | Format registry, `Op` model, job planning, engine runner, schema-v1 update-manifest parser (`update.rs`) and a standalone std-only Ed25519 verifier module not wired into update/CLI (`ed25519.rs`). **Zero dependencies**, builds and tests offline. |
| `crates/cli` | Package `zeidex-cli`; the binary it builds is **`zeidex-convert`** (`target/debug/zeidex-convert`), with `targets`, `convert`, `recipe`, `watch`, `tool`, `info`, `qr-make`, `tools`, `doctor`, `update`, `shred` and `integrate` subcommands. |
| `crates/localdrop` | Encrypted local file handoff to a phone. Own workspace (see below). |
| `app/` | Vite + React + TypeScript UI (`src/wheel`, `src/shelf`, `src/home`, `src/editor`, `src/jobs`), vitest suites under `test/`. `src/styles.css` holds the copy-any-ui-generated tokens plus the app's derived tokens. |
| `app/src-tauri` | The Tauri shell: commands (`describe`, `convert`, `doctor`, `install_engine`, drag hook), hardened on-demand engine downloader (`engine_manager.rs`), window setup. **Own workspace.** |
| `packaging/` | `fetch-engines.sh` (macOS/Linux) and `fetch-engines.ps1` (Windows) stage engines into `app/src-tauri/engines/`; `engines.json` pins every URL, version, size and SHA-256. `make-icons.py` renders all app icons and the NSIS artwork from `app/src-tauri/icons/icon.svg`. |
| `android/` | Git submodule (separate repository). Leave the pointer alone unless the task is Android. |
| `docs/AUDIT.md`, `specs/` | Design and audit notes that explain why engines are bundled or optional. |
| `BRAND.md`, `DESIGN.md` | Brand brief and copy-any-ui design tokens for the "Zeidex Workbench" UI (see UI design system below). |

Two workspaces by design: the root `[workspace]` is `crates/core` + `crates/cli` (no
dependencies, so they compile offline); `app/src-tauri` and `crates/localdrop` are separate
workspaces because they pull in the GUI and crypto graphs. `cargo test` at the root does **not**
cover them.

## Commands

| Command | Purpose |
|---------|---------|
| `cargo fmt --all --check` | Formatting for the root workspace |
| `rustfmt --check --edition 2021 --config-path rustfmt.toml app/src-tauri/src/*.rs app/src-tauri/tests/*.rs app/src-tauri/build.rs` | Formatting for the app crate (not in the root workspace) |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lints, warnings are errors |
| `cargo test --workspace` | Core + CLI tests |
| `cargo test --manifest-path crates/localdrop/Cargo.toml` | LocalDrop tests (own workspace) |
| `cargo check --manifest-path app/src-tauri/Cargo.toml` | Compile the Tauri shell (needs a C compiler for `ring`) |
| `cargo test --manifest-path app/src-tauri/Cargo.toml` | App-crate tests (same C toolchain requirement) |
| `cd app && npx tsc --noEmit` | Type check the UI |
| `cd app && npx vitest run` | UI tests (~70 s; the wheel suite waits out a real 3.4 s idle timer) |
| `cd app && npm run build` | `tsc --noEmit` then `vite build` |
| `npx copy-any-ui lint ./DESIGN.md` | Validate the design tokens (18 expected extension/unused-alias warnings, 0 errors) |
| `npx copy-any-ui apply ..\DESIGN.md --cwd app --css src/styles.css` | Regenerate the token/type/motion/font block in `app/src/styles.css` from `DESIGN.md`; add `--dry-run` to preview and `--no-install` to skip installing Fontsource packages |
| `cd android && ./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug --no-daemon` | Android unit tests, lint and debug APK (JDK 17, Android SDK 35, build-tools 35.0.0) |
| `bash packaging/fetch-engines.sh` | Stage Unix engines (set `ZEIDEX_ENGINE_COMPONENTS` to fetch a subset) |
| `bash packaging/verify-checksums.sh SHA256SUMS-<platform>.txt DIR` | Re-hash the files a sums file names (served names, dots instead of spaces) |
| `pwsh packaging/windows/smoke-install.ps1 -Setup <setup.exe>` | On real Windows: install silently, run a bundled engine, launch and wait for a window, uninstall, check for leftovers |
| `python3 packaging/make-icons.py` | Re-render every app icon (PNG/ICO/ICNS) and the NSIS header/sidebar from `app/src-tauri/icons/icon.svg`, using the `icon-small.svg` optical variant for 16–24 px; needs `rsvg-convert` |

On a Windows host without MSVC, the app crate checks work with the public llvm-mingw
toolchain: put its `bin` on `PATH`, set `CC=x86_64-w64-mingw32-clang.exe`, `AR=ar.exe`,
`CXX=x86_64-w64-mingw32-clang++.exe` and `RUSTFLAGS='-C linker=rust-lld'`. `tauri-build`
(embed-resource's `compile_for_everything`) already links the icon/version/Common-Controls
resource into binaries and test harnesses, so `build.rs` deliberately adds no second link
argument (doing so duplicates VERSION/ICON resources: CVT1100/LNK1123). `cargo test
--manifest-path app/src-tauri/Cargo.toml` runs on Windows (14 tests: 10 unit + 4
installer-config integration; one Unix-only symlink test runs on Linux). GUI launch and
installers still need Windows CI or real hardware.

### Building the Windows installer from Linux

Windows bundles are normally built on `windows-latest`. On a Linux host the same exe and NSIS
installer can be produced with `cargo-xwin` plus the system `lld-link`/`llvm-lib`/`clang-cl`
(`x86_64-pc-windows-gnu` is not viable: the WebView2 static lib is MSVC-only).

```
cd app/src-tauri && ZEIDEX_CROSS_RESOURCES=1 CARGO_BUILD_JOBS=3 \
  cargo xwin build --release --target x86_64-pc-windows-msvc
cd app && ./node_modules/.bin/tauri bundle --target x86_64-pc-windows-msvc --bundles nsis
```

`ZEIDEX_CROSS_RESOURCES=1` is required for an artifact: without it `build.rs` takes the
cross-check path and the exe ships with no icon, version block or manifest. `tauri bundle`
(not `tauri build`) is used because it does not recompile, so the exe it packages is the one
built with the resources. Bundling needs a host NSIS 3.x (`makensis`, `/usr/share/nsis`); the
installer is unsigned and must still be smoke-tested on a real Windows machine — a successful
cross build proves it compiles and packs, not that it runs.

The Windows engine tree has to be staged from `packaging/fetch-engines.ps1` on Linux
(`msiextract` for the MSIs, `7z` for the zips, micromamba `--platform win-64` for the conda
packages) and then packed exactly like CI does: `7z a -t7z -mx=9 -md=64m -ms=256m -mmt=2
engines.7z . -x!7z.exe -x!7z.dll -x!engines.7z`, leaving only `7z.exe`, `7z.dll` and the
archive beside it for `windows/hooks.nsh`. `packaging/fetch-engines.sh` then has to be re-run
to restore the Unix tree, because both share `app/src-tauri/engines/`.

CI (`.github/workflows/build.yml`) runs fmt, clippy, `cargo test --workspace`, the app crate
checks, `tsc`, vitest, `cargo-audit` over all three lockfiles and `npm audit`, then the bundles
on `ubuntu-24.04`, `windows-latest` and both macOS runners. A package artifact upload fails the
run when the file is missing (no `continue-on-error`), the sums are re-verified against the
names GitHub serves, and `windows-install-smoke` installs the uploaded setup, launches it and
uninstalls it on a real Windows runner. Keep a change green against those steps before calling
it done. A cross build from Linux still proves only that it compiles and packs.

## How conversion works

1. `crates/core/src/formats.rs` maps extensions to formats.
2. `crates/core/src/ops.rs` defines `Op` (what the user asked for) and `TOOLS`, the ring the UI
   draws. `engine_for` / `ready` / `available` / `convert_ready` decide which tools and targets
   are offered — a tool with no engine is hidden, not shown and failed.
3. `crates/core/src/plan.rs` turns an `Op` plus inputs into a `Plan` of command steps.
4. `crates/core/src/runner.rs` executes the plan and surfaces `MissingTool` instead of a panic.
5. `crates/core/src/tools.rs` is the lookup registry: search order, per-platform `known_dirs`,
   bundled layouts (`bin`, `Library/bin`, `program`, `Contents/MacOS`, nested `*.app`), install
   hints and relocation env.

Adding an operation means touching all five: a format or `Op` variant, a `ToolDef` entry, an
`engine_for` mapping, a planner branch, and a runner `require(...)`. A new engine also needs an
entry in `packaging/engines.json` with a verified SHA-256 and a block in both fetch scripts, or
`crates/core/tests/bundle.rs` fails.

Archive extraction has a second safety boundary: after 7z writes the staged `extracted/` tree and
before the runner renames it to the destination, `archive_guard::validate_extracted_tree` walks it
with `symlink_metadata` (never recursing through links). Ordinary relative symlinks that resolve
inside the root are preserved (software tarballs use them); absolute links, links whose lexical
target escapes the root, Windows junctions/reparse points and FIFOs/sockets/devices are rejected,
as are trees over the entry/byte budgets. The validate-before-rename ordering lives in
`runner::commit_output_dir`, which runs only for the final `Op::Extract` directory output; generated
directory outputs (frame strips, etc.) are not archive trees. The engine downloader has its own
stricter parallel validator in `engine_manager.rs` (it rejects every link, because engine archives
never need them).

## Update rules

- `packaging/updates/manifest.json` is the single registry; `android/updates/manifest.json`
  must stay byte-for-byte identical. Schema is v1 (`manifest_version: 1` + a `packages`
  array). The Rust parser in `crates/core/src/update.rs` is a zero-dependency structural
  parser scoped to the top-level `"packages"` array: it handles JSON escapes, braces inside
  strings, and arbitrary whitespace, requires `manifest_version: 1` and a `"packages"` array,
  then per package a non-empty id/name/platform/version, a positive `version_code`, an
  `https://` URL with a non-empty host and no userinfo/whitespace/control characters, a 64-hex
  `sha256`, first-wins duplicate ids, and either both or neither of `signing_key_id` +
  128-hex `signature`. Unknown keys and invalid entries are ignored, not rejected.
  Android's `UpdateChecker.parseManifest` is stricter for the selected Android entry (exact
  id/platform, URL host with no userinfo, certificate-pin match) but also ignores unknown
  keys. Legacy object-shaped `packages` layouts are rejected by both.
- A SHA-256 digest is **not** a publisher signature, and no Ed25519 verification is
  integrated into desktop updates: `update.rs` has no `RELEASE_SIGNING_KEYS`,
  `verify_signature` or `zeidex-update-package-v1` canonical payload, and the CLI implements
  no `update --verify` and never prints a `checksum-only` status. `ed25519.rs` is a standalone
  std-only verifier (tested, exposed as `pub mod` only) that no production update/CLI path
  calls. The CLI `update` lists the compile-time bundled manifest by default and prints any
  `signature` field as `informational, not verified here`; `update --manifest PATH` lists an
  explicitly supplied local file labelled external/unverified. It must never read a manifest
  implicitly from the current working directory (an earlier CWD-relative override let a local
  `packaging/` tree masquerade as the bundled registry). Never invent a key, signature,
  certificate pin or digest.
- Android additionally pins `OFFICIAL_CERT_SHA256` in `UpdateChecker.kt`. It accepts an APK
  only when the archive signer matches both the pinned official certificate and the installed
  app certificate; missing/different pins fail closed.
- Releases must actually be published at the manifest URLs. The marketing site currently
  returns its SPA HTML for `/updates/manifest.json`; the Android client detects the non-JSON
  body and falls back to the raw GitHub manifest. The desktop CLI never fetches a manifest —
  `update` lists the bundled one by default (or an explicit `--manifest` file).

## Engine rules

- `app/src-tauri/engines/` is generated and gitignored; never commit engine binaries.
- Every download is pinned by URL + version + size + SHA-256 in `packaging/engines.json`. If a
  hash cannot be verified by an actual download or an official digest, the entry does not ship.
  Never invent a hash to make a script run.
- Windows bundles LibreOffice and Calibre (`msiexec /a` unpacks the MSI into the real
  `program/` + `share/` layout); Unix leaves them optional because their archives are 300–400 MB
  and are not relocatable. `rembg` is never bundled (needs a Python runtime); only its `u2net`
  model ships.
- The Windows fetch script packs the staged tree into `engines/engines.7z` when
  `ZEIDEX_PACK_ENGINES=1` (CI sets it; a plain run stays loose for `tauri dev`). NSIS cannot map
  a data block past 2 GB, and `app/src-tauri/windows/hooks.nsh` unpacks the archive during setup.
  Keep `7z.exe` and `7z.dll` out of the archive: the hook needs them. Because the unpacked tree
  is created after installation, `NSIS_HOOK_POSTUNINSTALL` removes `$INSTDIR\engines` recursively
  (and then `$INSTDIR`) so uninstall does not leave the engine tree behind.
- Nothing is downloaded on startup. A missing engine is fetched only when the user asks for it
  in the Engines panel (`install_engine`), and a file dragged from a browser is fetched only
  after it is dropped. There is no automatic update check.
- PDF → XLSX is not offered: LibreOffice registers no `calc_pdf_import` filter, so the planner
  refuses it instead of producing a mislabeled file. `.livp` is refused for the same reason
  (unsupported input, not a conversion failure). PDF → DOCX/PPTX and every office route need the
  matching LibreOffice component (Writer/Impress/Calc); without it the job fails with the
  `office_component_missing` diagnosis rather than a generic error.

## UI design system

- `BRAND.md` is the brand brief (character, references, rejected alternatives);
  `DESIGN.md` is the input for `copy-any-ui`, not a hand-written stylesheet. Change the design
  there and run `npx copy-any-ui apply ..\DESIGN.md --cwd app --css src/styles.css` from the
  repo root. **Never hand-edit inside** `/* copy-any-ui:imports:start */ … /* end */` or
  `/* copy-any-ui:start */ … /* end */` in `app/src/styles.css`; apply rewrites them and keeps
  backups in `app/.copy-any-ui/` (gitignored).
- `copy-any-ui` generates the light/dark semantic tokens in `html:root` (`--background`,
  `--foreground`, `--card`, `--muted-foreground`, `--primary`, `--primary-foreground`,
  `--border`, `--destructive`, `--ring`, chart tokens), the type scale, radius, `--cui-*`
  motion tokens and the Fontsource imports. The app's `:root` only adds derived tokens
  (`--sheet`, `--seg`, `--seg-line`, `--accent-soft`, `--sub` via `color-mix()`) and app-only
  colours (`--accent-ink`, `--ok`, `--on-ok`, shadows). Use the semantic tokens in TSX
  (`bg-background`, `text-muted-foreground`, `border-border`, `text-destructive`, `bg-border`,
  `var(--primary)`, …), not removed names like `bg-bg`, `text-muted`, `border-line`, `text-bad`.
- Keep the unlayered `html body` / `html.clear` override rules **after**
  `/* copy-any-ui:end */` in `styles.css`: they restore the translucent studio sheet and the
  transparent wheel/orb windows that the generated `html body` background would cover.
- Fonts are self-hosted through `@fontsource/ibm-plex-sans-arabic` and
  `@fontsource/ibm-plex-mono` (imports inside the markers); never load fonts from a CDN. The
  app makes no runtime network requests.
- Motion uses the generated calm `--cui-*` tokens (durations, `--cui-ease-out`,
  `--cui-press-scale`); keep the `prefers-reduced-motion` rules working.
- `copy-any-ui lint` warnings about `shadow`/`borderWidth`/`borderColor` component sub-tokens
  and unreferenced palette aliases are expected.

## Conventions

- Rust: `rustfmt.toml` at the root governs both workspaces; no `unwrap()` on fallible I/O in
  library code, return `Result` and let `MissingTool` carry the tool name and install hint.
- TypeScript: strict, no `any` in new code; Tauri calls go through `app/src/lib/api.ts`, never
  `invoke()` from a component.
- Comments explain *why* a thing is done (a platform quirk, a workaround), not what the line does.
- Tests: a bug fix gets a regression test beside the unit that broke; engine expectations belong
  in `crates/core/tests/bundle.rs`.
- Do not commit, tag, build installers, or push unless the user asks for it in the current
  conversation.
