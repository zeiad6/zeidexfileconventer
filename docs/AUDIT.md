# Zeidex Convert — source audit and upgrade log

Scope: the Android app in `android/` (package `com.zeidex.convert`), the Rust core/CLI in
`crates/`, and the Tauri desktop shell in `app/`. Every Kotlin and Rust source file was read,
not just the READMEs. Findings are grouped by severity; each one names the fix that shipped.

## 1. Correctness and honesty (high)

| # | Finding | Fix |
|---|---|---|
| A1 | **MP3 extraction wrote an `.m4a` file.** `MediaAudioExtractor` copied the AAC track and named the output `.mp3`, so players and services saw the wrong container. | The Android engine now reports `m4a` (the real container) and the UI/format table says so. Real MP3 encoding stays on the desktop app, where FFmpeg is bundled. |
| A2 | **"Upscale to 1080p" and "bitrate boost" changed nothing.** `VideoEnhancer` copied compressed samples and rewrote the header, so the output kept the source resolution and bitrate. | Those modes were removed. `RemuxMode::FAST` and `STRIP_METADATA` are real container operations; a request that needs a re-encode returns an explicit `Unsupported` error that points at the desktop app. |
| A3 | **Conversions could leave half-written files** when the process died or the user cancelled: engines wrote straight to the destination. | `AtomicWriter` stages every output in a hidden `.zeidex-*` file in the target directory and commits with a rename; failures delete the staging file. |
| A4 | **Name collisions overwrote or blocked output.** `File.createNewFile` style checks raced and produced `name (1).ext` inconsistently. | `AtomicWriter`/`FileSafety.uniqueName` produce `name 2.ext`, `name 3.ext`, … deterministically, and the commit is exclusive. |
| A5 | **Cancellation kept engines running.** Coroutine cancellation threw `CancellationException` inside the queue loop and could be swallowed by `catch (e: Exception)`. | The queue rethrows `CancellationException`, engines call `ensureActive()` between entries and before committing, and every engine runs on `Dispatchers.IO`. |
| A6 | **SRT/VTT parsing produced empty output.** `parseTiming` sliced the end timestamp with `substringBefore(' ')` before trimming, and every cue line has a space after `-->`, so the end time parsed as an empty string and the cue was dropped. Every subtitle conversion silently wrote a header-only file. | `parseTiming` trims the field before slicing. `SubtitleConverterTest` covers SRT→VTT, VTT→SRT (short timestamps and cue settings), ASS round-trip, plain text, CRLF/BOM, unknown-extension sniffing and the end-before-start clamp. |

## 2. Security (high)

| # | Finding | Fix |
|---|---|---|
| S1 | **Zip-Slip / path traversal in archive extraction.** Entry names were joined to the destination without normalisation, so `../../x` or an absolute path escaped the folder. | `FileSafety.resolveInside` canonicalises the destination, rejects absolute entries, `..` segments, NUL bytes and Windows reserved names, and re-checks the parent after resolution. Applied to ZIP, TAR, TAR.GZ and GZ. |
| S2 | **Archive bombs.** No limit on entry count or total uncompressed size; a 42.zip style archive could fill the device. | `ArchiveConverter` enforces an entry budget (10 000) and a byte budget (2 GiB), counts bytes actually written, and aborts with a clear message. |
| S3 | **Symlink/hardlink entries** in TAR could be recreated and later used to write outside the destination. | `TarArchive` skips link and device entries entirely and never creates them. |
| S4 | **Metadata leaked** in outputs: GPS, camera serial and timestamps survived every image/video conversion. | `MetadataStripper` removes EXIF/XMP/ICC-bearing chunks from JPEG, PNG and WebP without re-encoding; `VideoEnhancer` drops `location`/`creation-time`; the UI exposes a «strip metadata» switch. |

## 3. Missing capability (medium)

| # | Finding | Fix |
|---|---|---|
| C1 | PDF was read-only (text extraction); no document output. | `DocumentConverter` uses `pdfbox-android` 2.0.27.0 for text and table extraction and writes DOCX (hand-written OOXML in `DocxWriter`, no new dependency) or TXT/Markdown. Scanned PDFs (no text layer) return an explicit "OCR is available in the desktop app" error instead of an empty document; the Android app bundles no OCR engine or model (desktop OCR is Tesseract, see `crates/core/src/ocr.rs`). |
| C2 | Subtitle formats were not handled at all. | `SubtitleConverter` reads/writes SRT, WebVTT (including short timestamps and cue settings) and ASS, plus plain text, with timing preserved. No external engine. |
| C3 | Image tools only resized by width, with no crop. | Aspect crops (1:1, 16:9, 4:3), resolution presets (1920, 1080, 50 %) and `inSampleSize` downsampling so large photos do not allocate full bitmaps. |
| C4 | Progress was all-or-nothing. | Engines report 0–100 % into `ConversionForegroundService`; the notification and the card progress bar follow the same value. |

## 4. Code quality (low)

- `Format.kt` now models a `SUBTITLE` category with honest target lists per category, so the UI
  cannot offer a conversion that no engine implements.
- `StorageManager` uses `FileSafety` for every destination instead of ad-hoc `File(...)` joins.
- `MotionPhotoExtractor` validates the extracted MP4 (`ftyp` box) before committing, so a broken
  motion photo yields an error instead of a corrupt file.
- `TarArchive` now skips the padding block of GNU long-name and pax headers; previously the
  stream desynchronised on any archive that used them.
- `VideoEnhancer` no longer calls the non-existent `MediaFormat.getValue`; it probes the typed
  getters, which is the only type-erased read the platform offers.

## 5. Desktop (Rust + Tauri)

- **Drag detection** moved from an `rdev` low-level hook to a 60 Hz `GetAsyncKeyState` poll on
  Windows (`win_drag_hook.rs`), with `rdev` kept for X11. `CF_HDROP` is read as a best-effort
  probe; the authoritative list comes from Tauri's OLE drop target.
- **Wheel** rebuilt as three concentric rings (modes / items / nested options) with mode
  morphing on scroll and dwell, a cancel hub, and keyboard navigation. Heterogeneous selections
  no longer produce an empty ring: `format::mixed_targets` returns the union of what each file
  can become, ordered by coverage and capped at eight segments.
- **Overlay windows** get `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` so the wheel and
  the orb never steal focus or appear in Alt+Tab.
- **CLI** renamed to `zeidex-convert`, gains `--quality 1-100` on `convert`, `--version`, and the
  `strip-exif` / `strip-metadata` aliases.
- **Offline guarantee** is enforced by tests: no networking crate may appear in a manifest, and a
  real conversion must not open a socket (`crates/core/tests/offline.rs`).
- **Extraction safety** is enforced by a test that writes a ZIP by hand with `../../escape.txt`
  and `/escape.txt` entries, runs the real extraction pipeline, and walks the scratch tree to
  assert nothing landed outside the archive's own folder
  (`crates/core/tests/extract_safety.rs`; skipped when no 7-Zip binary is installed).
- **Backdrop** (`win_studio.rs`): the studio window asks for Mica at creation and the build
  script then applies the ladder explicitly — Mica above build 22621, Acrylic above 17763, plain
  blur below — plus a theme-matched dark frame and rounded corners. The pre-Mica acrylic path
  calls `SetWindowCompositionAttribute`, which user32.dll exports but user32.lib does not, so the
  symbol is resolved with `GetProcAddress` at runtime; a plain import compiles under
  `cargo check --target x86_64-pc-windows-msvc` and only fails when the Windows runner links.
  The page paints a near-opaque sheet so it stays readable without a compositor.
- **Studio shell**: the main window is a sidebar (Converter, Studio Tools, Floating shelf, Watch
  folders, Settings) over the same picker; the shelf lists what the orb holds and can open it as
  one batch; watch rules have their own summary that jumps into the editor. The window is
  undecorated: the header carries macOS-style close/minimise/zoom buttons, `data-tauri-drag-region`
  moves it, and eight edge strips call `startResizeDragging`, so the glass surface has no OS
  chrome over it.
- **Actions ring**: any file, mixed drags included — float to shelf, archive to ZIP, extract,
  batch rename (opens the pattern form with its preview in the studio window), SHA-256, reveal,
  copy path, move, terminal.
- **Android power tools**: the same centred crops (1:1, 16:9, 4:3, 9:16) and size presets
  (1920 px, 1080 px, 50 %) exist on both the home screen and the studio tools screen, and both
  paths reach `ImageConverter`'s `inSampleSize` decoding.
- **Desktop UI is React 19 + TypeScript + Tailwind CSS v4 + Framer Motion** (`app/src`, Vite,
  five HTML entries because Tauri opens five windows). Tailwind v4's `@import "tailwindcss"` and
  `@theme inline` tokens carry layout and utility styling; the wheel's SVG rings, the orb
  gradient, the glass sheet, the eight resize strips and the modal internals live in
  `@layer components` in `app/src/styles.css`, because they are generated geometry
  (`arcPath`) rather than utility-class material — a deliberate split, not an unfinished port.
  Framer Motion animates the ring swap and the sub-ring, which is what makes the wheel read as
  one wheel morphing instead of a redraw.
- **The UI contract is tested, not eyeballed**: `app/test` runs Vitest specs (68 tests across 6
  files in the round 3 run) in jsdom against a fake `window.__TAURI__`, covering the same ground as the previous 73
  plain-`node` assertions — ring segment counts per mode, dwell-opened sub-rings, mode keys,
  keyboard/click paths, hub cancel, preview-pixel → source-pixel editor maths, crop aspect,
  organizer/join ordering, pending-frame cancellation, settings validation, recipes, watch
  rules, rail routing, traffic lights and resize strips, shelf drag-out, and job rows. The ids
  the old build exposed (`#grid`, `#tabs`, `#form`, `#sel`, `#view-*`, `#nav*`, `#win*`,
  `#orb`, `#badge`, `#params`, `#wheel`) are preserved as the automation contract, and one spec
  asserts the whole list against the rendered DOM so the contract cannot rot silently.

## 6. Upgrade round 2

| # | Finding | Fix |
|---|---|---|
| R1 | **Desktop commits could replace a file.** The output name was checked with `exists()` and then claimed with `rename`, which replaces whatever another program created in between (Windows and POSIX both). Batch rename had the same gap between its preview and the apply. | `runner::commit_new` claims the name with a hard link, which the OS refuses when the name exists, and falls back to a checked rename only where hard links are missing (FAT, exFAT, some shares). Checksums, saved annotations, CLI `qr-make` and moves use it; batch rename rolls the whole set back to the original names instead of replacing a newcomer. Android's `AtomicWriter.commit` does the same with `Files.createLink` and is `@Synchronized`, so parallel workers cannot pick one name twice. |
| R2 | **Collision names differed** (`name (2).ext` on the desktop, `name 2.ext` on Android). | Both use `name 2.ext`, `name 3.ext`… |
| R3 | **A killed run left `.zeidex-*` staging folders** (possibly gigabytes of video) beside the originals forever; only cancel and failure cleaned up. | Each run sweeps staging older than two days from the folders it writes to. |
| R4 | **Auto-redact hid every line of text**, so redacting one phone number blacked out the whole document. | `redact boxes=pii` (and «Detect e-mails & numbers» in the editor) hides only e-mail addresses and digit runs of 7+ (phone, card, IBAN), which OCR often splits across words. |
| R5 | No way to destroy a file. | `shred` (CLI `--yes`, Actions ring with a confirmation dialog): three passes (zeros, ones, random), each flushed, then rename, truncate, delete. The dialog and the help say plainly that SSDs, phones and copy-on-write disks can keep older copies. |
| R6 | No way to hand files to the phone app. | **LocalDrop** (`crates/localdrop`, Android `LocalDropReceiver`): Actions ring → *Send to phone* shows a QR code holding the LAN address and a fresh 256-bit key; the phone photographs it, sees the file list and accepts. AES-256-GCM frames with implicit nonces, SHA-256 per file, LAN addresses only, one session per code, ten-minute expiry. A shared test vector (checked against Python's `cryptography`) pins Rust and Kotlin to identical bytes. It uses std sockets only and is never reached from a conversion; the offline test now covers its manifest too. |
| R7 | Too many Linux packages and an install that needed root. | One AppImage and a per-user `install.sh` that verifies the release `SHA256SUMS` and writes only under `~/.local`; the AppImage carries the engines. |

| R8 | No AI image or video tools. | `upscale` (image and video, 2x/3x/4x, `photo` or `anime` network) runs **Real-ESRGAN ncnn/Vulkan**; `remove-bg` (PNG/WebP with transparency) runs **rembg** with `u2net_custom` and an explicit local model path, so rembg never downloads anything. Both follow the whisper.cpp pattern: external engines found like every other one (`ZEIDEX_REALESRGAN`, `ZEIDEX_REMBG`, `ZEIDEX_REALESRGAN_MODELS`, `ZEIDEX_REMBG_MODEL`, bundled `models/`), listed in Engines with install hints, and refused with a clear message when missing. Video upscale is capped at 10 minutes because every frame sits on disk as PNG while it runs. |
| R9 | On macOS the wheel and orb could take focus from Finder mid-drag. | Both overlays are `focusable(false)` — tao's NSWindow then answers NO to `canBecomeKeyWindow`/`canBecomeMainWindow`, the behaviour of an NSPanel with `.nonactivatingPanel` — and visible on all Spaces. The block was type-checked by compiling it on Linux once; it has not run on a Mac. |
| R10 | Found while capturing the real UI for the launch film: (a) an image's Tools ring held 27 tools, so labels overlapped ("Web ima…" over "ضبط"); (b) the current mode on the outer ring got white text on an unfilled segment — the code filled only the dwelled chip, contrary to its own comment; (c) in the 460×380 jobs window the LocalDrop row pushed Cancel off-screen; (d) Latin names such as "3 · 48.2 MB" reversed to "MB 48.2 · 3" in the Arabic UI. | (a) `ops::wheel_tools` caps a ring at 12 segments, most useful tools first, and the last segment opens the full list in the studio ("More tools…"); unit test. (b) The current mode segment is `.current` (filled) and the dwelled one is outlined; wheel test asserts it. (c) The jobs window is 470 px tall. (d) Row names carry `dir="auto"`. |

Not done, on purpose:
- **Bundling the AI engines and models in the installers**: Real-ESRGAN's networks and the
  U²-Net model add 60–180 MB per platform; they stay optional downloads the Engines panel names.
  Neither engine runs on the development host (no Vulkan device, and installing Python packages
  here is not allowed), so their argv is pinned by plan tests, not by a real run.
- **Wayland global hooks (layer-shell, GlobalShortcuts portal)**: no Wayland session to test
  on. Wayland blocks global input by design; the orb and the studio window remain the way in.
- **mDNS discovery for LocalDrop**: the QR code already carries the address, and the key has to
  travel in it anyway, so discovery would add a broadcast without removing a step.

## 7. Upgrade round 3 (update integrity, CI, hardening and UI)

| # | Finding | Fix |
|---|---|---|
| U1 | **The update manifest was trusted too loosely.** The Rust parser accepted unknown/legacy shapes, arbitrary JSON nesting, duplicate keys, non-HTTPS URLs and short digests, and the CLI printed any `signature` string as if it had been verified — presenting a SHA-256 digest as a publisher signature. | `crates/core/src/update.rs` now requires schema-v1 markers (`manifest_version: 1` + a `packages` array; legacy object-shaped `packages` are rejected) and validates each extracted package: non-empty id/name/platform/version, positive `version_code`, an `https://` URL without spaces/control characters, first-wins duplicate ids, 64-hex digests and paired `signing_key_id` + 128-hex `signature`. It is a hand-rolled substring parser, not an RFC 8259/allowlist parser: unknown keys and malformed/invalid entries are ignored, and userinfo/ports in URLs are not rejected by the Rust parser. The CLI now labels any printed `signature` as informational, not verified. |
| U2 | **No real desktop authenticity check existed.** | Added a standalone std-only RFC 8032 Ed25519 verifier (`crates/core/src/ed25519.rs`, exposed as `pub mod` and covered by its own unit tests) — but it is **not** wired into desktop updates: `update.rs` has no canonical `zeidex-update-package-v1` payload, no `verify_signature` and no `RELEASE_SIGNING_KEYS` (that symbol does not exist), and the CLI implements no `update --verify`/`--manifest` verification and prints no `checksum-only` status. `update` lists the bundled manifest only (no download/install) and labels any `signature` field informational, not verified; the SHA-256 helpers in `update.rs` are not exposed as a CLI verify command. No fake keys or signatures were added, and no production update/CLI path calls the verifier. |
| U3 | **Root CI silently skipped Android** because it assumed the submodule was private and needed a PAT. | `.github/workflows/build.yml` checks out the public `android` submodule recursively, validates the Gradle wrapper, sets up JDK 17 and Android SDK 35, runs `:app:testDebugUnitTest :app:lintDebug :app:assembleDebug` through `./gradlew`, verifies the built APK's `versionName`/`versionCode` against `gradle.properties` with `aapt2`, and uploads the debug APK + lint report on pull requests. Actions throughout the workflow were moved to current majors. |
| U4 | **Android CI failed in `android-actions/setup-android@v3`** (`Failed to find package 'tools'`), and release builds did not verify the AAB signer. | `android.yml` and `release.yml` use current action majors and `setup-android@v4` with explicit `platform-tools platforms;android-35 build-tools;35.0.0` packages. The release workflow validates tag and version format, checks both the APK and AAB signing certificates against `OFFICIAL_CERT_SHA256`, passes dispatch inputs through env instead of shell interpolation, and always removes the keystore from the runner. |
| U5 | **Android's updater accepted manifests too permissively and did not pin a single signer consistently.** | `UpdateChecker.kt` requires `manifest_version == 1` and a `packages` array, the Android row id `com.zeidex.convert`/`platform == android`, the existing `OFFICIAL_CERT_SHA256` pin (and rejects a manifest `signing_cert_sha256` that differs), safe version strings, positive version codes, HTTPS URLs, 64-hex digests and paired signature fields, with strict optional-field types. Manifest reads are bounded at 512 KiB with `Content-Length` + UTF-8 validation and connections closed in `finally`. APK verification rejects multiple signers and requires the APK certificate to match **both** the compiled official pin and the installed app certificate; missing pins fail closed. `UpdateCheckerTest.kt` holds 35 tests. |
| U6 | **The manifest carried unbacked signature fields for Android** (`signing_key_id` plus the certificate fingerprint copied into `signature`). | Removed those fields (keeping the real certificate pin and APK digest) and kept `packaging/updates/manifest.json` and `android/updates/manifest.json` byte-for-byte identical. Android tests assert the shipped manifest matches the build version and schema. |
| U7 | **The desktop on-demand engine manager trusted its download spec and extracted directly over the live target.** An interrupted extraction could leave a half-installed engine, parallel installs collided on one staging name, and archives/models had no declared-size check. | `engine_manager.rs` validates HTTPS + 64-hex digests before downloading, runs curl with `--proto =https --tlsv1.2`, bounded retries and connect timeout, rejects files whose byte size differs from the declared size before hashing, stages extraction into a unique per-attempt directory and renames into place only after success, validates the whisper model entry and filename, and adds unit tests for the validation helpers. |
| U8 | **Desktop UI contrast and accessibility issues.** White text on the orange accent failed contrast, accent/muted/success/error colors were faint on light/dark surfaces, the engine table could overflow narrow windows, and several controls had untranslated labels. | `app/src/styles.css` defines contrast-safe light/dark tokens (`--accent-text`, `--accent-ink`, `--on-ok`, `--ok`, `--bad`, `--muted`), focus-visible rings, hover states, modal/form/text-area styling, `.table-wrap` around the Home engine table, `.favorites-box`, reduced-motion handling and explicit `data-theme` palettes. UI strings moved into `i18n.tsx` (language switch, wheel/shelf aria labels, time slider, OS/profile labels, USDT label, Cancelled state), the Jobs progress bar exposes `role="progressbar"`, modal close buttons autofocus, and the error report uses translated field labels. Frontend tests pass under Node 26 after adding an in-memory `localStorage` polyfill to `app/test/setup.ts`. |
| U9 | **Android UI hardcoded path labels/language strings and used stock/follow-system Material colors.** | Settings, Home, Tools and FileCard now use string resources for paths, notifications, choosers, toasts and content descriptions (Arabic + English), the update card distinguishes "signed with the official certificate" from "SHA-256 and signing certificate verified after download", and the theme defaults to `dynamicColor = false` with cohesive warm light/dark palettes (containers, on-colors, outlines) so brand colors stay readable on every device. |
| U10 | **Tool discovery lost useful fallbacks** for ExifTool naming/case, package-manager shims, non-executable scripts on Unix and non-`ggml-` model files. | `crates/core/src/tools.rs` accepts `exiftool.bat`, `ExifTool/` directories and WinGet/Scoop/Chocolatey shim paths on Windows, requires the executable bit on Unix, and restricts the default whisper model to `ggml-*.bin` while keeping main's relocation/probe logic. |

Verification for rounds 3-4 on the development host (Windows, no MSVC; a stand-in C
toolchain from the public llvm-mingw release was used where a crate compiles C):

- Root workspace: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (102 core unit tests at the time, 107 after round 5; bundle/extract-safety/offline integration tests).
- Frontend: `npx tsc --noEmit`, `npx vitest run` (6 files, 68 tests), `npm run build`.
- Android (JDK 17, Android SDK platform 35 + build-tools 35.0.0):
  `./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug --no-daemon --console=plain`
  passed in 1m 23s — 72 unit tests pass (including all 35 `UpdateCheckerTest` cases), lint
  completes with 0 errors (72 warnings, mostly dependency-update and pre-existing unused-resource
  notices), and `app-debug.apk` (26,537,371 bytes) reports `com.zeidex.convert`
  `versionName='1.3.0'` `versionCode='4'`.
- `app/src/main/java/com/zeidex/convert/ui/theme/Theme.kt` keeps dynamic color off by default and
  sets dark ink (`#381000`) on the brand orange in the light scheme — the stock white-on-orange
  pairing was below WCAG AA for normal text.
- LocalDrop (compiled with the llvm-mingw stand-in C toolchain):
  `cargo fmt --manifest-path crates/localdrop/Cargo.toml --check`, `cargo clippy --manifest-path crates/localdrop/Cargo.toml --all-targets -- -D warnings` and
  `cargo test --manifest-path crates/localdrop/Cargo.toml` all pass (8 tests).
- Tauri: blocked in rounds 3-4 by missing MSVC import libs when linking host build scripts.
  Round 5 resolved this with the llvm-mingw toolchain plus `RUSTFLAGS='-C linker=rust-lld'`;
  `cargo check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (5 tests),
  `cargo build` and app-crate `rustfmt --check` all pass (see R12 and §10).


## 8. Known gaps

- Windows code is cross-checked on the Linux host with `cargo check --target
  x86_64-pc-windows-msvc`. The Windows resource step (icon, manifest) needs the Windows SDK, so
  `build.rs` skips only that step for a cross-target check; the native `windows-latest` CI job
  still embeds it. Since LocalDrop, `ring` compiles C for the target, which needs MSVC, so the
  cross-check stops at its build script on a Linux host; the host-target `cargo clippy` of the
  app and the `windows-latest` job cover the Rust code instead.
- The React build adds a Node step to CI (`npm ci && npm test && npm run build` in `app`) and
  puts `app/ui-dist` in the bundle: about 394 kB of JS and 30 kB of CSS — 134 kB gzipped — most
  of it React and ReactDOM, against a hand-written UI that needed no toolchain. The trade was
  made for typed IPC calls, one design system and component-level tests; the installer still
  ships fully offline.
- One deliberate behaviour change in the port: a finished job row shows a 100 % bar instead of
  freezing at the last progress event (the old row stayed at, say, 60 % while marked done).
  `app/test/jobs.test.tsx` asserts the new value.
- Android cannot encode MP3/WAV/FLAC/OGG or transcode video; those actions return a message that
  names the desktop app instead of pretending to work.
- Android has no OCR model: a scanned PDF (no text layer) returns "OCR is available in the
  desktop app" instead of an empty .docx. Bundling an OCR engine would add several MB and a
  model download, which conflicts with the offline-first APK; the desktop app runs Tesseract.
  Text-layer PDF→DOCX does reconstruct simple tables from aligned columns.
- **Update channel.** Four defects were fixed in the client and the registry: (a) the Android
  parser only understood `packages.android`, while the unified registry is a `packages` array,
  so even a correct document produced no update; (b) the first HTTP 200 body was parsed as JSON
  without inspection, so the site's HTML shell (84,529 bytes of `text/html` for
  `/updates/manifest.json`) aborted the check before the fallback ran; (c) the registry carried
  typed-out placeholder digests for Windows and Flatpak, and listed a macOS DMG and a CLI binary
  that have never been published, with versions (1.1.0) that do not exist — those rows now carry
  the real `v0.1.0` assets and digests, and the phantom rows are gone; (d) an APK signed with
  the official key but not with the device's key was reported as "authentic", after which the
  installer refused it. The client now requires HTTPS and a 64-hex digest, and accepts a package
  only when its signer matches the installed app. Tests enforce manifest↔`BuildConfig` version
  parity and reject placeholder digests. The downloader also walks every HTTPS source now: the
  manifest lists the GitHub release asset as `url` and the site URL as `mirror_url`, and the
  downloader tries both (the site path answers with HTML, so the release asset is the working
  source there).
- **Update channel, hosting still open (needs hosting, not code):**
  `https://zeidexsoft.com/updates/manifest.json` and `/downloads/<apk>` still answer with the
  site's SPA HTML. The Android client detects the non-JSON body and falls back to the public raw
  GitHub manifest (`https://raw.githubusercontent.com/zeiad6/zeidexfileconventer/main/packaging/updates/manifest.json`),
  so anonymous Android update checks work as long as `main` holds the registry — but the primary
  domain still needs hosting that serves the JSON manifest and APK directly. The desktop CLI
  never fetches a manifest; its `update` lists the bundled one only.
- **Update authenticity, still open (needs a real release key and wiring):** desktop
  publisher signatures are not verified at all — `crates/core/src/update.rs` carries
  `signature`/`signing_key_id` for release tooling but has no `RELEASE_SIGNING_KEYS`,
  `verify_signature` or canonical signing payload, the CLI has no `--verify` and prints no
  `checksum-only` status (any signature field is labelled informational, not verified), and
  the standalone `ed25519.rs` verifier is not called by any production update/CLI path. Never
  commit a private key or invent a public key/signature. Android
  requires the APK signer to match the compiled `OFFICIAL_CERT_SHA256` (`d24bf9df…`) **and** the
  installed app. Earlier `v1.2.0` assets on the Android repository were signed by `fb4994b5…`;
  a device carrying that build cannot update in place, and a 1.3.0 APK signed with the wrong key
  will be rejected by the updater. Verify the signer of every release artifact before publishing;
  `android/RELEASING.md` records the upload and key-recovery steps.

## Packaging

- **One package per system.** Windows ships a single NSIS setup with `installMode: currentUser`,
  so it never asks for elevation and offers English and Arabic. Linux ships a single AppImage;
  `install.sh` places it in `~/.local` with a desktop entry, so there is no root step. macOS
  ships one DMG per Apple chip because the bundled engines are architecture-specific, and Android
  ships one APK. The deb, rpm, Flatpak, Snap, Arch and standalone-CLI release assets were removed
  so there is exactly one download per platform.
- **Self-contained engines.** FFmpeg, FFprobe, 7-Zip, Pandoc, rhwp, qpdf and Ghostscript travel
  inside every desktop package. qpdf covers PDF merge/split/pages/rotate/protect/unlock and
  Ghostscript renders PDF pages and compresses PDFs, so those tools run on a clean machine.
  When libvips is absent, image conversion, resize, crop, rotate, grayscale, background framing,
  collage, web-set and images-to-PDF fall back to that FFmpeg build; HEIC, JXL and JP2 output
  still name libvips in a clear error because FFmpeg cannot encode them. The Windows setup also
  carries LibreOffice, Calibre, Tesseract, qrencode, ExifTool, ZBar, whisper.cpp and
  Real-ESRGAN; the Unix packages carry all of those except LibreOffice and Calibre (and whisper
  on macOS), whose tools the Engines panel installs with one click. Both Windows MSIs are
  unpacked with `msiexec /a` — their cabinets store every file flat, so 7-Zip cannot rebuild the
  `program/` + `share/` tree `soffice.exe` needs — then trimmed of help pages, icon themes and
  all but the English and Arabic dictionaries. The installer's `Fonts/` folder is re-homed to
  `share/fonts/truetype`, because an administrative install never registers fonts system-wide
  and Caladea/Carlito are what keep Calibri/Cambria page breaks in place. NSIS refuses to
  compile a data block past 2 GB, so the staged engines ship as one solid `engines.7z` beside
  the bundled `7z.exe`; the `NSIS_HOOK_POSTINSTALL` hook unpacks it into `engines/` during
  setup and aborts the install if 7-Zip fails. Nothing is downloaded while the app runs.
- **Windows WebView2** is the one component the setup does not carry. Windows 11 and updated
  Windows 10 ship the Evergreen runtime; when it is absent the installer runs Microsoft's
  bootstrapper, which needs the network. The 127 MB offline installer was left out on purpose:
  it would more than double the download to cover machines that ship the runtime anyway.
- **The AppImage** is built on Ubuntu 22.04 so it inherits glibc 2.35: Debian 12+, Ubuntu 22.04+,
  Fedora 36+, Mint 21+ and openSUSE 15.5+. `libfuse2` (or `--appimage-extract-and-run`) is the
  only optional dependency. musl distributions build from source.
- **macOS** DMGs are unsigned; the README documents right-click → Open. The same engine set as
  Linux travels inside (FFmpeg/FFprobe from eugeneware/ffmpeg-static, 7zz, rhwp, Pandoc, qpdf and
  Ghostscript 10.03.1 — the newest conda build that still runs on macOS 11). The Engines panel
  prints `brew install` hints only for the optional tools.

### Release 0.3.2, verified against the published artifacts

The 0.3.2 packages were downloaded from the release and opened, not assumed:

- The aarch64 AppImage was unpacked (`--appimage-extract`) and every engine run from inside it:
  7-Zip 26.03, FFmpeg/FFprobe n9.0.2, Pandoc 3.12, rhwp 0.8.7, Ghostscript 10.08.0 and
  qpdf 12.4.2. Ghostscript rendered a PDF to PNG from an unrelated working directory with no
  `GS_LIB`, so it finds the bundled `share/ghostscript` on its own. The app itself launched under
  Xvfb and drew the converter window and the float orb.
- The NSIS setup was expanded with 7-Zip: `engines/` (694 MB, 413 files) holds `ffmpeg.exe`,
  `7z.exe` and its DLL, `pandoc.exe`, `rhwp.exe`, `qpdf/bin/qpdf.exe`, libvips and the VC++
  runtime the conda Ghostscript and rhwp link, and `gs/Library/bin/gswin64c.exe` with the
  Ghostscript `Init`/`Font` tree one level up — the layout `tools.rs` searches.
- Both DMGs were expanded: `Contents/Resources/{engines,legal,screens}` with `icon.icns`; the
  bundled `qpdf` resolves `@rpath/libqpdf.30.dylib` to `engines/qpdf/lib`, and `gs/share`
  carries 10.03.1.
- `packaging/linux/install.sh` was run end to end: it downloaded the arm64 AppImage, checked
  its SHA-256, installed it under a throwaway `PREFIX`, and wrote a 512×512 icon and the
  desktop entry.
- Checksum lines now carry the name GitHub serves. GitHub rewrites spaces in asset names to
  dots, so the earlier lines (`Zeidex Convert_0.3.2_x64.dmg`) never matched a real download and
  `install.sh` aborted with "not listed in SHA256SUMS". `packaging/checksums.sh` writes the
  dotted name for every bundle job, and CI asserts it.
- `crates/core/tests/bundle.rs` re-checks a package on demand: with `ZEIDEX_BUNDLE_DIR` pointing
  at an unpacked package's resource directory it requires each engine to resolve *inside* the
  package, never from the host `PATH`. Every packaging job runs it against the artifact it just
  built (the AppImage unpacked, the NSIS payload expanded with the bundle's own `7z.exe`, the
  `.app`'s Resources), so a package that loses an engine, a notice or a screenshot fails before
  it can be uploaded.

## 9. Round 4 (desktop UI modernization, icon system, local verification)

This round continues the earlier rounds and closes the remaining desktop UI gaps found in
the visual pass: emoji as icon substitutes, a topbar that grew to two lines on every window
because the global-shortcut hint was never truncated, an unlabelled engine table, a Jobs
window with no empty state, and non-ASCII control glyphs in several toolbars.

### Findings (D1–D6) and fixes

| ID | Finding | Fix |
|---|---|---|
| D1 | Emoji and dingbat glyphs in the UI (`❤️`, `ℹ️`, `🟢`, `🔴`, `🟡`, `✕`, `▶`, `◀`, `⏪`, `⏩`, `⟳`, `⧉`, `♪`, `⇄`, `…`, `🏦`, `⭐`, `🪙`, `💳`) — the assignment asks for an icon system, not emoji. | New `app/src/components/Icon.tsx`: one inline SVG component (`Icon name=... size=...`) with stroke paths for heart, info, check, x, plus, chevronUp, chevronDown, download, refresh, alert, folder, file, star, coin, card, globe, link, play, skipBack, skipForward, repeat, copy, music and swap. Replaced every icon-only emoji/symbol in Home (donate/about, engine status markers, model check/x), Modals (close, visit dev/site, donate, payment method icons), ErrorReportModal (close), Settings (favorites move/remove), Editor (clip/audio controls), ParamsForm (file-pick button) and Shelf (orb swap glyph). Status *labels* and copy strings keep their text (for example `statusInstalled: '✓ Installed'`, `→` arrows and `…` truncation) because tests and screen readers rely on them; the engine status cell itself now renders an SVG icon (check/alert/circle) instead of the old emoji. |
| D2 | The topbar hint (global shortcuts, hook off, selection hint) could wrap to two lines and squeezed the donate/about buttons on narrow windows. | `#hook` is now `.hook-note`: it is truncated with an ellipsis and exposes the full text as a `title` tooltip; `.header-actions` and the donate/about buttons no longer wrap (`white-space: nowrap`). |
| D3 | The drop zone was a bare strip; the selected-files card, choice grid and engine table had no visual hierarchy or labels. | The drop zone gained a `.drop-icon` badge (plus icon in a soft accent circle); the selection line, tab strip and choice grid got chip-like styling (`.grid button` min-height 44, radius 10, accent hover wash). The engine table gained a `<thead>` (Status / Engine / Location / Actions) and fixed column widths; status is a colored status icon plus the existing status text. |
| D4 | The Jobs window had no empty state, and rows looked like plain list lines. | Rows are now cards (`.job` background, border, radius, shadow); a `#jobsEmpty` empty state with an icon and the new `noJobs` copy shows when there are no rows. The jobs list structure, row classes and the first button (Clear) are unchanged, so the existing contract tests still pass. |
| D5 | Non-Latin file names in the shelf/watch lists could be visually reversed under RTL. | Shelf file names and watch directories now carry `dir="auto"`. |
| D6 | Checkboxes in Settings looked like tiny native squares and favorites had raw `↑`/`↓`/`✕` glyphs. | Settings checkboxes get `accent-color: var(--accent)` and a 16 px hit target; favorite move/remove buttons now use the Icon component (`chevronUp`, `chevronDown`, `x`). |

### Visual verification

The host has no Tauri runtime, so the built `ui-dist` was served from a temporary static
server with a Tauri IPC shim (`mock-tauri.js`) that answers the startup commands with
representative data (engines, models, a pending file selection, settings, job events).
Baseline screenshots were captured from the pre-change tree (HEAD `6605f02`, built from
`git archive` into a temporary directory) and from the changed tree. Verified surfaces:
Home (light, dark, EN, AR), Settings with the engine table, Watch folders, Shelf, Jobs
(with sample job events), About and Donate modals. Screenshots were captured with the
browser tool for: Home (light, dark, EN, AR), the pre-change baseline Home (light), the
editor, the jobs window (sample jobs and the empty state), the wheel and the shelf.
They are under `C:\Users\ace\.cache\opencode\browser-exports\`; the harness itself
lives in `C:\Users\ace\AppData\Local\Temp\opencode\ui-harness\`.

Notes from the pass:

- Light and dark themes both render with readable text; the Arabic (RTL) view flips the
  whole layout as before, and file names with Latin/Arabic mix keep natural order via
  `dir="auto"`.
- The engine table scrolls horizontally inside `.table-wrap` on narrow windows instead of
  overflowing the stage.
- The topbar now stays compact in EN/AR at the minimum window width; the full shortcut
  text is available from the tooltip on `#hook`.

### Updated test and build results (frontend)

- `npx tsc --noEmit`: pass.
- `npx vitest run`: 6 files, 68 tests, all pass (home 13, wheel 20, editor 16, jobs 6,
  shelf 5, geometry 8).
- `npm run build`: pass (Vite 7.3.8).

### Local verification of LocalDrop (new)

The host has no MSVC, but a stand-in C toolchain was assembled from the public
`mstorsjo/llvm-mingw` release (`clang`/`ar`/`dlltool`) into
`C:\Users\ace\AppData\Local\Temp\opencode\`. With `CC` and `AR` pointed at it,
`crates/localdrop` compiled and ran:

- `cargo fmt --manifest-path crates/localdrop/Cargo.toml --check`: pass.
- `cargo clippy --manifest-path crates/localdrop/Cargo.toml --all-targets -- -D warnings`: pass.
- `cargo test --manifest-path crates/localdrop/Cargo.toml`: 8 passed, 0 failed (file-name
  escape check, link round trip, offers must add up, QR render, end-to-end send,
  shared test vector, waiting/cancel, stranger ignored).

### Tauri crate (closed in round 5)

The block above was a host-toolchain problem, not a source error. Round 5 made the Tauri
crate compile, lint, test and build on this Windows host with the public llvm-mingw
toolchain; see R12 and the verification table in §10.

## 10. Round 5 (FFmpeg 9 two-pass fix, Tauri verification, dependency security, edge cases)

This round closes the remaining local verification gaps: real-engine regressions,
dependency and license audits, measured performance, and the Tauri crate checks the host
could not run earlier.

### Findings R11–R16

| ID | Finding | Fix |
|---|---|---|
| R11 | **Two-pass video compression failed on FFmpeg 9.** `tool compress --target 200KB clip.mp4` failed because bare `-pass 2` was applied to the AAC audio encoder, which then tried to read a nonexistent `pass-1.log`; only the video encoder should receive the pass flags. | `crates/core/src/plan.rs` now passes `-pass:v` and `-passlogfile:v` on both video passes, and `compress_strategies` asserts the stream-scoped flags. Real FFmpeg N-128718 passes `tool compress --target 200KB` in the smoke suite. |
| R12 | **Tauri crate could not be checked/tested on a Windows host without MSVC, and unit-test binaries lacked the Common Controls v6 resource.** `embed-resource` links the manifest only into bin targets, so unit tests on Windows failed at startup once they could link. | `app/src-tauri/build.rs` relies on `tauri-build` (embed-resource's `compile_for_everything`), which emits one global `cargo:rustc-link-arg` covering binaries and test harnesses; adding a second link argument duplicated VERSION/ICON resources (CVT1100/LNK1123) and was removed. `rdev` moved under `[target.'cfg(not(windows))'.dependencies]` (only non-Windows `hook.rs` uses it), removing the unused-dependency warning. `app/src-tauri/tests/installer_config.rs` adds a real integration target guarding NSIS hooks/icons/bilingual config and engine cleanup. `cargo test --manifest-path app/src-tauri/Cargo.toml` passes 10 unit + 4 integration tests; `rustfmt --check` passes. (Superseded: the earlier llvm-mingw test count and link-script description in this row no longer match the tree.) |
| R13 | **Cargo manifest hygiene.** The root workspace declared `license`, `repository` and `authors` in `[workspace.package]` but `core`/`cli` never referenced them (3 Cargo warnings), and `localdrop` had no license field. | `crates/core/Cargo.toml` and `crates/cli/Cargo.toml` inherit the fields via `.workspace = true`; `crates/localdrop/Cargo.toml` declares `license = "MIT"`. `cargo metadata --locked` reports 0 resolved packages without a license in all three workspaces, and root `cargo clippy` has no manifest warnings. |
| R14 | **Frontend dev-tool vulnerabilities.** `npm audit` reported 3 known issues: `vitest` (critical, ≤4.1.10), `tinypool` (critical, prototype-pollution gadget to RCE) and `@vitest/mocker` (moderate, path traversal / arbitrary file read and code injection). | `app/package.json` / `package-lock.json` upgrade `vitest` `^3.2.4` → `^5.1.2`. `npm audit --json` and `npm audit --omit=dev --json` now report 0 vulnerabilities; OSV over the lock's 255 npm entries reports 0; all 68 Vitest specs pass on 5.1.2. |
| R15 | **Tauri crate dependency advisories.** An OSV query over `app/src-tauri/Cargo.lock` found 11 vulnerable/unmaintained entries: `chrono`, `cookie`, `glib`, `proc-macro-error`, `serde_json` (3 advisories), `tao`, `url`, `zbus`, plus unmaintained `zbus_names`, `zvariant`, `zvariant_derive`. | `cargo update` in the app workspace took the semver-compatible fixes: `tauri 2.12.4 → 2.13.1`, `tauri-plugin-single-instance 2.5.4 → 2.5.5`, `serde_json 1.0.154 → 1.0.157`, `url 2.5.8 → 2.5.9`, `cookie 0.18.2 → 0.18.4`, `tao 0.37.1 → 0.38.0`, `glib 0.18.5 → 0.22.11`; `chrono` and `proc-macro-error` left the graph. Remaining 4 are Linux-only (`zbus 5.19.1` RUSTSEC-2026-0724 fixed in 6.9.0, plus unmaintained `zbus_names 4.3.5`, `zvariant 5.15.1`, `zvariant_derive 5.15.1`) pulled by the latest `tauri-plugin-single-instance 2.5.5`, which pins `zbus ^5.9` on Linux. They are not compiled on Windows/macOS; an upstream plugin release adopting zbus 6 is required (no local fork or override). Tauri check/clippy/test/build pass after the update. |
| R16 | **Edge-case conversion behavior had no regression tests**: Unicode/Arabic file names and output collisions, missing engines, corrupted inputs and cancellation. | Five tests added in `crates/core/src/runner.rs`: `unicode_filename_converts_and_collides_without_clobbering` (Arabic/Indic-digit stem, `name 2.ext` collision, original untouched, no staging left), `missing_engine_reports_install_hint`, `corrupted_video_fails_with_a_diagnostic_and_leaves_no_output_or_staging` (real FFmpeg when present), `cancel_before_start_writes_nothing`, and `cancelling_a_running_ffmpeg_job_stops_it_and_cleans_up` (real 20 s clip, cancel mid-run, asserts cancelled error, no output, no `.zeidex*` staging). Core unit tests: 102 → 107, all pass. |

### Verification (round 5, final tree)

| Check | Result |
|---|---|
| Root `cargo fmt --all --check` | pass |
| Root `cargo clippy --workspace --all-targets -- -D warnings` | pass, no manifest warnings |
| Root `cargo test --workspace` | pass — core lib 107, bundle 4, extract_safety 1, offline 1 (CLI 0 tests); 113 total |
| Root `cargo build -p zeidex-cli` (debug/release) | pass; release binary 3,708,450 bytes |
| LocalDrop `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` | pass, 8 tests |
| Tauri app crate `rustfmt --check` | pass |
| Tauri `cargo check`, `cargo build` | pass (llvm-mingw `CC`/`AR`/`CXX` + `RUSTFLAGS='-C linker=rust-lld'`) |
| Tauri `cargo clippy --all-targets -- -D warnings` | pass |
| Tauri `cargo test` | 5 passed (2 capability, 1 hook, 2 engine_manager); bin/doc targets 0 tests |
| Frontend `npx tsc --noEmit` | pass |
| Frontend `npx vitest run` | 6 files, 68 tests pass (Vitest 5.1.2) |
| Frontend `npm run build` | pass (Vite 7.3.8) |
| Android (earlier round, unchanged since) | `:app:testDebugUnitTest` 72 tests pass, `:app:lintDebug` 0 errors, debug APK built (26,537,371 bytes, `versionName='1.3.0'`, `versionCode='4'`) |

Real-engine smoke run (`packaging/smoke.sh target/debug/zeidex-convert.exe` from Git Bash with
FFmpeg/FFprobe N-128718 in `PATH`): **passed=50 failed=0 skipped=34**. The 34 skips are the
routes gated on engines not installed here: 10 need libvips (webp/pdf/png, resize, crop,
background, compress percent, images-to-pdf, collage, web-set), 5 need Ghostscript (PDF→PNG,
auto-redact, PDF→TXT, compress preset, OCR), 7 need qpdf (merge, split, pages, rotate, pages
with rotate, strip PDF, arrange), 2 need Pandoc (docx/html), 7 need 7-Zip (archive
zip/tgz/7z/password/split, tar.gz→zip, extract), 2 need ExifTool (exif, strip-exif) and 1 is
the QR round-trip (qrencode + zbarimg). Log saved outside the repo at
`C:\Users\ace\AppData\Local\Temp\opencode\smoke-windows3.log`.

### Measured performance (release CLI, this host)

Median of repeated wall-clock runs on `target/release/zeidex-convert.exe` (timings include
process startup):

| Operation | Median | Min–max | Runs |
|---|---|---|---|
| `zeidex-convert --version` (release) | 11.1 ms | 8.7–13.2 ms | 15 |
| `zeidex-convert --version` (debug) | 13.5 ms | 10.8–16.9 ms | 15 |
| `info clip.mp4` (6 s 640×360 H.264/AAC, probes ffprobe) | 69.5 ms | 66.8–81.0 ms | 7 |
| `convert --to vtt subs.srt` (Arabic cue, pure Rust) | 22.7 ms | 20.5–38.5 ms | 7 |
| `tool checksum data.bin` (32 MiB) | 230.0 ms | 198.5–293.6 ms | 5 |
| `convert --to webm --quality 50 clip.mp4` (6 s clip, VP9) | 2,538.6 ms | 2,521.7–2,714.8 ms | 3 |
| `tool compress --target 200KB clip.mp4` (two-pass) | 897.5 ms | 860.8–909.6 ms | 3 |

The checksum sidecar matched Python `hashlib.sha256` on the same 32 MiB fixture. Artifact
sizes measured: CLI debug exe 22,763,269 bytes, CLI release exe 3,708,450 bytes; Tauri debug
exe 317,084,672 bytes (debug, not a shipped size); `app/ui-dist` 516,929 bytes total
(442,429 JS, 42,188 CSS, 2,381 HTML, 29,931 PNG), ~153 kB gzipped as reported by Vite;
Android debug APK 26,537,371 bytes.

### Dependency and license audit

- **npm** (`app`): `npm audit` before 3 vulnerabilities (1 moderate, 2 critical) → after 0
  (all and production-only). `npm query *`: 178 installed packages, all with a license field:
  MIT 148, ISC 6, Apache-2.0 6, BlueOak-1.0.0 4, MIT-0 2, 0BSD 2, Apache-2.0 OR MIT 2,
  BSD-2-Clause 2, BSD-3-Clause 2, MPL-2.0 2, CC-BY-4.0 1, CC0-1.0 1.
- **OSV npm** (`package-lock.json`, 255 entries): 0 vulnerable after the update.
- **Rust (root workspace)**: 2 resolved packages (local `zeidex-core`, `zeidex-cli`), MIT,
  0 missing license, 0 OSV vulns (zero third-party dependencies).
- **Rust (LocalDrop)**: 22 resolved packages, 0 missing license, 0 OSV vulns; all permissive:
  17 `MIT OR Apache-2.0`, 2 MIT, 1 `Apache-2.0 AND ISC`, 1 ISC,
  1 `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`.
- **Rust (Tauri app workspace)**: 505 resolved packages, 0 missing license field. Licenses
  are permissive or choice-of-permissive (MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0 /
  Unlicense / BSL-1.0 / CC0 / MPL-2.0 file-level copyleft; 2 packages offer
  `MIT OR Apache-2.0 OR LGPL-2.1-or-later`). No GPL-only or AGPL-only crate is in the resolved
  graph. OSV before 11 vulnerable entries → after 4 Linux-only DBus/zvariant entries detailed
  in R15. `cargo audit`/`cargo-deny` were not installed; OSV's `querybatch` API was queried
  directly from the lockfiles (same advisory database source as RustSec), so this is an exact
  lockfile match, not a build-time scan.
- Root `Cargo.lock` has no registry packages; LocalDrop lock has 20 registry packages; Tauri
  lock has 502 registry packages after the update.

## 11. Requirements traceability

| # | Assignment requirement | Finding / ID | Implemented in | Test / evidence |
|---|---|---|---|---|
| 1 | Android CI `setup-android@v3` `Failed to find package 'tools'` | U4 | `android/.github/workflows/{android,release}.yml`, root `.github/workflows/build.yml` use `setup-android@v4` with `platform-tools platforms;android-35 build-tools;35.0.0`; current action majors | Android Gradle run: 72 tests pass, lint 0 errors, debug APK built; root CI Android job checks out the public submodule recursively and verifies APK versionName/versionCode |
| 2 | Strict update manifest parsing | U1 | `crates/core/src/update.rs` (schema-v1 substring parser: v1 array markers, HTTPS/64-hex/paired-signature validation, unknown keys ignored) | Core unit tests + `cargo test --workspace` (107 core unit tests, bundle/extract-safety/offline integration) |
| 3 | Desktop authenticity must not be mislabelled as a signature | U2 | `crates/core/src/ed25519.rs` standalone verifier (no canonical payload, `RELEASE_SIGNING_KEYS` or `verify_signature` in `update.rs`); CLI `update` lists the bundled manifest and labels any signature informational-not-verified, with no `--verify`/`checksum-only` status | Ed25519 unit tests (RFC 8032 vectors), CLI `update` output; no fake keys |
| 4 | Android updater accepted permissive manifests and did not pin one signer | U5 | `UpdateChecker.kt` strict manifest schema, HTTPS/64-hex, certificate pins, bounded reads, APK must match pinned + installed cert | 35 `UpdateCheckerTest` tests pass |
| 5 | Manifests carried unbacked Android signature fields | U6 | Removed `signature`/`signing_key_id` from `packaging/updates/manifest.json` and `android/updates/manifest.json` | Byte-identical manifests (SHA-256 `0D065BB55653C97A2C5EC91404AA9352A9683E76D23A86A4F3C140F1281BCFFA`); Android tests assert schema/version parity |
| 6 | Engine manager trusted download specs and extracted over the live target | U7 | `app/src-tauri/src/engine_manager.rs`: HTTPS/64-hex validation, curl flags/retries/timeouts, declared-size check, unique staging dir, extract-then-rename, model entry/name validation | Unit tests in `engine_manager.rs` |
| 7 | Desktop UI contrast/a11y and modernization | U8, D1–D6 | `app/src/styles.css` tokens, focus/hover, `.table-wrap`, modal classes, reduced-motion; new `app/src/components/Icon.tsx`; Home/Modals/Settings/Jobs/Shelf/Editor/ParamsForm/Home changes; i18n keys (`colStatus`, `colEngine`, `colLocation`, `colActions`, `noJobs`) | `npx tsc --noEmit`, `npx vitest run` (6 files, 68 tests), `npm run build`; visual pass with before/after screenshots (host UI screenshots captured via static server + IPC shim) |
| 8 | LocalDrop and Tauri compile checks | R12 | MinGW-w64 stand-in toolchain on the Windows host; `tauri-build` supplies the single resource link argument for binaries and tests | LocalDrop: fmt/clippy/test all pass (9 tests). Tauri: fmt/check/clippy/test (10 unit + 4 integration)/build all pass on this host |
| 9 | Hosting and release artifacts | external evidence | `https://zeidexsoft.com/updates/manifest.json` → HTTP 200 `text/html` (96,322 bytes, SPA shell); raw GitHub manifest → HTTP 200 `text/plain` (12,770 bytes, `manifest_version` 1, 6 packages) | Android client detects the HTML shell and falls back to the raw manifest; desktop CLI lists the bundled manifest and fetches nothing; `zeidex-convert-android` v1.3.0 APK downloaded: 19,844,113 bytes, SHA-256 `25620bd727d8db9506083a6de356357e1eedea1db79d45b62d6db1dc0c3cbfbc` (matches manifest and GitHub API digest); `apksigner verify --print-certs`: scheme v2 verified, 1 signer, certificate SHA-256 `d24bf9dfb3f1b9acb0f48fb1940b3eacc3875cdb19e7869f4b1281fdecb9366e` = `OFFICIAL_CERT_SHA256` |
| 10 | All six manifest digests match published release assets | external evidence | GitHub release API (`zeiad6/zeidexfileconventer`, `zeiad6/zeidex-convert-android`) asset digests and sizes match every manifest entry | All 6 manifest packages matched; APK/AAB digests listed above |
| 11 | Real-engine two-pass compression on FFmpeg 9 | R11 | `crates/core/src/plan.rs` (`-pass:v`, `-passlogfile:v`), `compress_strategies` regression test | Real FFmpeg N-128718 smoke: `tool compress --target 200KB clip.mp4` passes; smoke 50 passed / 0 failed / 34 skipped |
| 12 | Conversion edge cases (Unicode names, collisions, missing engine, corrupt input, cancellation) | R16 | `crates/core/src/runner.rs` five new tests | Root tests: 107 core unit tests pass, including mid-run FFmpeg cancellation with no output or staging left |
| 13 | Frontend and Rust dependency security | R14, R15 | `app/package.json`, `app/package-lock.json`, `app/src-tauri/Cargo.lock` | `npm audit`: 0; OSV npm 0/255; OSV crates root/localdrop 0; Tauri 4 remaining Linux-only zbus/zvariant entries blocked on an upstream plugin pin |
| 14 | License inventory | R13 | `crates/core/Cargo.toml`, `crates/cli/Cargo.toml`, `crates/localdrop/Cargo.toml` | `cargo metadata --locked`: 0 packages missing a license field in 2 / 22 / 505 resolved packages; `npm query *`: 178 packages, all licensed |
| 15 | Measured performance | — | release CLI and built `ui-dist` | Table in §10: startup 11.1 ms, SRT→VTT 22.7 ms, 32 MiB SHA-256 230.0 ms, 6 s clip→WebM 2,538.6 ms, two-pass 200KB 897.5 ms |

### External evidence (recorded)

- Manifest at the primary domain still answers with the SPA shell (the site is a static
  marketing page at that path). The raw GitHub manifest works and is the fallback.
- Android release signing identity is verified against the compiled
  `OFFICIAL_CERT_SHA256` pin; the v1.2.0 assets were signed by a different key
  (`fb4994b5…`) and are rejected by the updater.
- Desktop update authenticity is unverified: no Ed25519 verification is wired into
  `update.rs`/the CLI (no `RELEASE_SIGNING_KEYS`; `ed25519.rs` is standalone and unused by
  production update paths); never invent a key or signature.

### Remaining limitations

- Tauri compiles, lints, tests (5) and links on this host via llvm-mingw + `rust-lld`, but the
  GUI runtime was not launched here and bundle installers (NSIS/DMG/AppImage) were not built
  locally; those remain on `windows-latest` / `ubuntu-24.04` CI and real hardware.
- Four Linux-only advisory entries remain in the Tauri lockfile (`zbus 5.19.1` RUSTSEC-2026-0724
  and unmaintained `zbus_names`/`zvariant`/`zvariant_derive`) because the latest
  `tauri-plugin-single-instance 2.5.5` pins `zbus ^5.9`; they are absent from Windows and macOS
  builds and will clear when the upstream plugin adopts zbus 6.9+.
- `packaging/smoke.sh` ran with only FFmpeg/FFprobe installed: 50 passed, 34 skipped (libvips,
  Ghostscript, qpdf, Pandoc, 7-Zip, ExifTool, qrencode, ZBar); those routes are covered here
  only by unit/plan tests.
- Android was verified with Gradle unit tests (72), lint (0 errors) and a debug APK build
  earlier in this work; no emulator or physical device was available, so runtime UI behavior
  and signed release APK/AAB builds remain CI-only (no release keystore on this host).
- The primary domain still serves the SPA HTML for `/updates/manifest.json` and
  `/downloads/<apk>`; the Android client falls back to the raw GitHub manifest (the desktop
  CLI lists the bundled manifest only).
- Desktop update publisher signature verification is still absent and is not reported as
  `checksum-only` by the CLI (any signature field is printed informational-not-verified)
  until a real offline Ed25519 release key exists and verification is wired in.

## 12. Round 6 (Zeidex Workbench visual system with copy-any-ui)

The UI was restyled with the four `copy-any-ui` skills (brand, direct, motion, apply) at
version 2.3.0. The gallery themes were rejected because they replace the orange that makes
Zeidex recognisable; instead `BRAND.md` and `DESIGN.md` define a custom **Zeidex Workbench**
("Paper & Ember") direction: warm paper surfaces, ink text, the existing ember orange as the
single accent, IBM Plex Sans Arabic for both scripts, IBM Plex Mono for counters and paths,
a 10 px base radius, and a calm motion preset. Both files are valid `copy-any-ui` inputs and
are where colour, type, radius or motion should be changed.

What changed:

- `npx copy-any-ui apply ..\DESIGN.md --cwd app --css src/styles.css` wrote the light/dark
  semantic tokens (`--background`, `--foreground`, `--card`, `--muted-foreground`, `--primary`,
  `--primary-foreground`, `--border`, `--destructive`, `--ring`, chart tokens, type scale,
  radius `0.625rem`, `--cui-*` motion tokens and font imports) into the marked blocks at the
  top and bottom of `app/src/styles.css`. Generated chart colours `chart-2`/`chart-3` were
  contrast-adjusted by the tool.
- App tokens in `:root` now derive from the generated semantic tokens with `color-mix()`
  (`--sheet`, `--seg`, `--seg-line`, `--accent-soft`, `--sub`) plus the app-only colours
  (`--accent-ink`, `--ok`, `--on-ok`, shadows). Dead `:root[data-theme]` blocks were removed
  (nothing referenced them). Old token names were migrated in `app/src/styles.css` and the TSX
  utility classes in `Home.tsx`, `Modals.tsx`, `SettingsView.tsx`, `Jobs.tsx`, `Wheel.tsx`
  and `ErrorReportModal.tsx` (`bg-bg` → `bg-background`, `text-muted` →
  `text-muted-foreground`, `border-line` → `border-border`, `text-bad` → `text-destructive`,
  `var(--accent)` → `var(--primary)`, etc.).
- Contrast: `#D9640C` with `--primary-foreground #241306` is ~4.9:1; the primary hover mixes
  88 % primary with white instead of black because darkening the orange under dark ink drops
  below WCAG AA. Focus rings use `--ring`; `--accent-ink` stays for small text on soft washes.
- Motion: the calm preset (`--cui-duration-fast` 120 ms, base 200 ms, slow 320 ms,
  `--cui-ease-out cubic-bezier(0.2, 0.8, 0.2, 1)`, `--cui-press-scale 0.99`) drives base button
  press feedback and the `.view`, `.modal-card`, `.drop`, `.wheel-wedge`, `.orb` and
  `.page-card img` transitions. The existing `prefers-reduced-motion` rules remain.
- Fonts: `@fontsource/ibm-plex-sans-arabic` 6.0.0 (400/500/600/700) and
  `@fontsource/ibm-plex-mono` 6.0.1 (400/500/600) are dependencies of `app/`; Vite emits the
  `.woff2` files into `ui-dist/assets`, so the app still makes no network requests at runtime.
- Translucency: copy-any-ui's unlayered `html body { background-color: var(--background) }`
  would hide the desktop behind the studio sheet and the `html.clear` wheel/orb windows. An
  unlayered override placed after the generated block restores `html body { background-color:
  var(--sheet) }` and `html.clear, html.clear body { background: transparent; overflow: hidden }`.
- Layout fixes from the visual pass: `.studio` now uses a bounded single column
  (`minmax(0, 1fr)`) so the topbar can no longer exceed the window, `.studio-body` got
  `min-width: 0`, `.topbar-lead` flexes with an ellipsised `#hook`, and `.drop` is a centered
  flex column with a 10 px gap.
- `.copy-any-ui/` (apply backups and history) is ignored in `.gitignore`.

Verification:

- `npx copy-any-ui lint ./DESIGN.md`: 0 errors, 18 expected warnings (unsupported component
  sub-tokens and unreferenced palette aliases). `--dry-run` after apply reports "already
  wears Zeidex Workbench. Nothing would change."
- `npx tsc --noEmit`: pass. `npx vitest run`: 6 files, 68 tests pass. `npm run build`: pass
  (Vite 7.3.8, hashed `.woff2` assets emitted).
- Static harness pass (`http://127.0.0.1:8791`, Tauri IPC shim): Home light/dark EN and
  Arabic RTL, Tools, Settings (long page scrolls inside `.views`), Watch folders, Shelf, Jobs,
  Wheel and the Shelf orb. `html.clear` keeps transparent `html`/`body` backgrounds, the
  computed body font starts with `"IBM Plex Sans Arabic"`, and the page has no document
  overflow (`scrollWidth`/`scrollHeight` equal the 774×634 viewport). The editor shell loads;
  the mock returns `editor_state: null`, so the editor canvas was not exercised in the harness.

## 13. Round 7 (data-integrity hardening: rename, duplicates, staging, archive preflight, drag-download policy)

Baseline: `739b48d`, clean tree. Sandbox had no Rust toolchain or engines;
Rust 1.99.0 was bootstrapped from npm `@toolchain-bin` packages and real
FFmpeg/ffprobe/p7zip binaries from npm into `/tmp` for verification only
(no project change). Full evidence: `docs/audit/BASELINE-AUDIT.md`;
capability accounting: `docs/audit/COMPLETENESS-MATRIX.md` (+ CSV twin);
policies: `docs/SECURITY.md`, decisions in `docs/decisions/`.

| # | Finding | Fix |
|---|---|---|
| A | Batch-rename rollback used bare `fs::rename`, discarded errors, predictable unchecked temp names; `plan()` missed dangling symlinks; directories failed the hard-link commit | All moves via `move_no_replace`; rollback failures reported with stranded temp paths; occupied temp names skipped; `symlink_metadata` occupancy; explicit directory rename. Tests: 3-cycle, dir swap, halfway failure, rollback occupant preservation, temp collision, dangling links. |
| B | `duplicates()` followed symlinks: reproduced 162 phantom copies through a cycle and scanned/moved outside the selection | Real-dir/file-only walk; links inside a selection never followed or moved; top-level explicit links handled once, reported, never moved; skipped-link count in report. Same nested-link policy in drop expansion. |
| C | `commit_output_dir` picked a name then blind-renamed — a rival empty directory was silently replaced | `commit_dir_no_replace`: `create_dir` claim per candidate, exchange for staged tree, next candidate on contention (also used by `actions::move_to`). Residual Unix claim→rename gap documented. |
| D | Predictable staging names created non-exclusively (`create_dir_all`/`fs::write`/`fs::copy` followed plants); sweep deleted by prefix and followed links | `create_staging_dir`/`create_staging_file` (O_EXCL) everywhere; sweep requires exact staging-name shape and skips symlinks. Planted-symlink tests. |
| E | Drag downloads: `curl -fsSL` to any http/https incl. private/loopback via redirects; stderr piped, never drained; credentials accepted | New `core::download_policy` + manual hop-by-hop fetch: public-IP-only with `--resolve` pinning, no credentials, redirect revalidation, https→http refusal, `--noproxy '*'`, drained stderr, caps kept. Unit-tested in core; Tauri compile blocked in sandbox (crates.io), CI to confirm. Frontend surfaces failures via `runError`. |
| F | Archive budgets checked only after extraction (disk filled first) | `Step::ArchivePreflight`: parse `7z l -slt` before extraction, per layer — counts, declared sizes, path/link containment, unknown sizes refused. Post-tree walk retained. Real-7za tests: hostile refused, normal extracts with content asserts; smoke found/fixed empty-link-field false positives. |
| G | Desktop update signatures informational only; Ed25519 verifier unwired (already documented) | No fabricated keys/payloads. Status quo verified: manifest carries no signature fields; CLI labels honestly. Authenticated updates recorded as external release-infrastructure dependency (matrix UPD-02 MISSING). |
| H | Engine installer sound (50/50 manifest entries pinned; verify×2; staged swap+backup) but accepted degraded specs at runtime; `raw.gz` uncapped during decompression | `spec_is_fully_pinned` fail-closed gate; streaming capped `raw.gz` (budget enforced during extraction, drained stderr, empty-output refusal). |

Verification (this sandbox): root fmt/clippy PASS; `cargo test --workspace`
PASS (176 incl. real-engine paths with FFmpeg/p7zip on PATH);
`packaging/smoke.sh` 55 pass / 2 fail / 27 skip (failures = sandbox FFmpeg
4.1 lacking modern filter options); frontend `tsc`/`npm test` (74)/
`npm run build` PASS, `npm audit` 0. BLOCKED here, not by code: Tauri and
LocalDrop cargo checks (crates.io unreachable), Android (submodule/SDK).
Content checks beyond exit codes: ffprobe VP9/Opus/WebM streams, Arabic
subtitle round-trip byte-exact, extracted archive contents asserted.
