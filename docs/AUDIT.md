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
| C1 | PDF was read-only (text extraction); no document output. | `DocumentConverter` uses `pdfbox-android` 2.0.27.0 for text and table extraction and writes DOCX (hand-written OOXML in `DocxWriter`, no new dependency) or TXT/Markdown. Scanned PDFs fall back to OCR through Tesseract when the desktop engine is available; the app states when it is not. |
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
- **The UI contract is tested, not eyeballed**: `app/test` runs 48 Vitest specs (159 assertions)
  in jsdom against a fake `window.__TAURI__`, covering the same ground as the previous 73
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

## 7. Known gaps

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
  manifest lists the site URL first and the release asset as `mirror_url`, and the site answered
  that path with HTML, so the mirror was the only working file but was never tried.
- **Update channel, still open (needs hosting, not code):** `https://zeidexsoft.com/updates/manifest.json`
  and `/downloads/<apk>` answer with the site's SPA HTML, and the fallback lives in a private
  repository, so an anonymous device cannot read any manifest. Separately, the `v1.2.0` asset on
  the Android repository is signed by `fb4994b5…`, while the client, both manifests and the
  keystore use `d24bf9df…`; a device carrying the former cannot install the latter in place.
  `android/RELEASING.md` records the upload and key-recovery steps.

## 8. Desktop hardening round (2026-11)

Every item below was reproduced first, then fixed, and each fix carries a test. The Android
app was not touched in this round.

### Correctness

| # | Finding | Fix |
|---|---|---|
| B1 | A legacy non-UTF-8 file name panicked the runner: `split_name()` built the output name with `to_str().unwrap()`. | `split_name()` keeps the stem as an `OsString` (`commit_new_survives_a_non_utf8_name`). The CLI reads `args_os()` and splits on `OsString`, so a name it cannot decode still converts. |
| B2 | `PDF → XLSX` produced a file LibreOffice never wrote, or failed with a generic error. | Removed from `Category::Pdf::outputs()`; the planner refuses with "LibreOffice cannot import a PDF into a spreadsheet…" and `convert_ready("xlsx")` is false. LibreOffice registers `writer_pdf_import`, `impress_pdf_import` and `draw_pdf_import`, never `calc_pdf_import`. |
| B3 | An office route with only part of LibreOffice installed failed as a generic "conversion failed". | `diagnostics::office_component_missing` names the missing Writer/Impress/Calc component in Arabic and English. |
| B4 | `.livp` (an Apple Live Photo, which is a zip) was offered as an image input and failed at the engine. | Refused up front with the real remedy: rename to `.zip`, extract, convert the still or the `.mov`. |
| B5 | UTF-16 subtitles decoded as mojibake; a subtitle with no cues wrote an empty file and reported success. | `subtitle::decode` honours UTF-16 LE/BE and UTF-8 BOMs; zero cues is an error (`utf16_subtitles_keep_their_text`, `a_file_without_cues_fails_instead_of_writing_an_empty_subtitle`). |
| B6 | Dropping an empty folder finished "successfully" with no outputs. | The runner returns `no files found in <dir>` (`an_empty_folder_is_an_error_not_a_silent_success`). |
| B7 | `dehaze` trusted PPM headers: a hostile width/height overflowed the pixel-count multiply. | Dimensions are range-checked and multiplied with `checked_mul` (`hostile_ppm_headers_are_rejected_without_overflowing`). |
| B8 | A PNG whose recorded length did not match its data could be read as an image. | The size is validated per chunk (`a_size_that_does_not_match_its_png_is_rejected`). |

### Security

| # | Finding | Fix |
|---|---|---|
| B9 | `download_dragged_url` passed a dragged URL to `curl` with no scheme, extension or size limit, and could leave a temp file behind. | `DROP_EXTS` allowlist, 8 KB URL cap, 512 MB cap, `--proto =http,https -L` with redirect protocol enforcement, `--` terminator, null stdin, kill + cleanup on failure (`browser_drag_only_accepts_known_extensions`, `drag_downloads_reject_bad_schemes_and_types_before_spawning_curl`). |
| B10 | `reveal` / `open_output_folder` would hand any string to `explorer`, `xdg-open` or `open`, including a relative path or one with a quote or newline. | Both require an absolute, existing path, reject `"`/newline, and pass arguments as `OsString` (`reveal_refuses_relative_and_missing_paths_without_launching_anything`, `folder_actions_refuse_bad_paths_before_launching_anything`). |
| B11 | `open_url` opened whatever an error hint contained. | Allowlist of `http`, `https`, `mailto`; `ShellExecuteW` on Windows, `open` on macOS, `xdg-open` on Linux — no shell string. |
| B12 | LocalDrop spent its stranger-pairing budget on silent TCP connections, so a port scan could lock pairing out. | `Fail::Ignored` for a connection that sends nothing within `HELLO_FIRST` (150 ms in tests, 1 s in production) (`silent_connections_do_not_spend_the_stranger_budget`). |
| B13 | The engine manager extracted first and verified later, and two installs could write the same `engines/` tree. | SHA-256 is checked immediately before extraction, into a timestamped staging directory, under `INSTALLING: Mutex<()>`; the whisper model is re-verified on the same path. |
| B14 | `move_no_replace`'s fallback could overwrite a file that appeared between the check and the rename. | The fallback claims the destination with `create_new` and copies, never `rename` over an existing name. |
| B15 | The "copy error report" text included the home directory. | `health::format_error_report` redacts `HOME` / `USERPROFILE` (`error_report_hides_the_home_directory`). |

### Jobs and UI

- `Event::Start`/`Done` now carry byte counts, so the Job Center shows input size, output size,
  percent and elapsed time from real events; a finished row is only marked done after the output
  exists.
- A failed row has Retry (`retry_job`, backed by `LAST_JOBS`) and "Remove from list" (UI only —
  nothing is deleted from disk), plus collapsed technical details. An empty list explains itself.
- Home shows a five-stage strip (Files → Operation → Options → Convert → Result) driven only by
  real `start` / `done` / `failed` / `cancelled` events; a failure renders a failed result, never
  a success.
- Design tokens (`--space-*`, `--radius-*`, `--shadow-*`, `--text-*`, `--duration-*`,
  `--ease-out`) replace repeated literals; `:root[dir="rtl"] .dir-glyph` mirrors only genuine
  directional icons (`→` is a mapping glyph and is not flipped). File names and meta lines use
  `dir="auto"`.

### Packaging and CI

- `packaging/verify-checksums.sh` re-hashes the files a sums file names under the dotted names
  GitHub serves; it fails on a missing file, a tampered file or an empty list.
- `packaging/windows/smoke-install.ps1` installs the setup silently, asserts `zeidex-app.exe`,
  `uninstall.exe`, the unpacked `engines\ffmpeg.exe`, runs `ffmpeg -version`, waits for the first
  window, stops the app, uninstalls and fails on leftovers.
- CI: artifact uploads are gated to PRs and tags, fail when the file is missing
  (`if-no-files-found: error`, no `continue-on-error`), every packaging job re-verifies the sums
  against the served name, and a `security` job runs `cargo-audit` over all three lockfiles plus
  `npm audit --omit=dev --audit-level=high`. `windows-install-smoke` runs the script above on the
  uploaded artifact, and the tag build runs it before publishing.
- Two advisories were cleared by updating the lockfile: `url` 2.5.8 → 2.5.9
  (RUSTSEC-2026-0592) and `cookie` 0.18.2 → 0.18.3 (RUSTSEC-2026-0594).

### Still open

- Windows runtime evidence comes from the `windows-install-smoke` CI job. A local Linux host can
  cross-build and pack the setup, which is not the same claim; see `docs/CI.md`.
- No office route (PDF → DOCX/PPTX, DOCX → PPTX, ebook conversion) could be executed on the
  audit host: only `libreoffice-calc-nogui` is installed, and all PDF imports fail with
  "source file could not be loaded". The code path, the component diagnosis and the filter names
  are verified; the conversion itself is not.
- `whisper`, `rembg`, `libvips`, `zbarimg`, `qrencode`, `ebook-convert` and `qpdf` are not
  installed on the audit host, so transcription, background removal, the vips path, barcode and
  QR reading, ebooks and qpdf-based PDF editing were not executed here.
- RustSec warnings with no fix available: unmaintained `chrono`, `proc-macro-error`, `zbus_names`,
  `zvariant`, `zvariant_derive`; yanked `async-executor 1.14.0`, `clipboard-win 5.4.1`.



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

## 9. Page-by-page OCR (2026-12)

### Why the old path could not work

`Op::Ocr` rendered the whole document into one `tiffgray` at 300 dpi and handed that to
Tesseract in a single pass. Three consequences: a page that already carried a text layer was
recognised again (slower, and worse than the layer it replaced), one unreadable page failed the
whole document, and there was no way to ask for "pages 3-4". Arabic had a fourth problem: a
layer read back through Ghostscript `txtwrite` is in **visual** order, so the words of a line
come out reversed, and reusing it silently produced mirrored Arabic in the output.

### What it does now (`crates/core/src/ocr.rs`)

1. One `txtwrite` pass gives the real page count and each page's existing text. The count is
   what the PDF says, not what a TIFF naming pattern suggests.
2. A page whose layer passes `has_text_layer` (20+ alphanumerics, 4+ words) and whose RTL share
   is under 5% is copied as a page (`pdfwrite`, `-dFirstPage=N -dLastPage=N`) and its text is
   normalised. No raster, no recognition.
3. Every other page is rendered `pnggray` at 72–600 dpi (default 300), oriented by Tesseract OSD
   when `rotate=auto`, turned with FFmpeg (`transpose=1` for 90°, `hflip,vflip` for 180°,
   `transpose=2` for 270°), and recognised in one `tsv txt pdf` pass. The TSV is only read for
   the mean word confidence; the text comes from the `.txt`.
4. `pdfwrite` merges the page PDFs in order. Output is a searchable PDF, plain text with one
   form feed **between** pages, Markdown with a heading per page, or JSON with each page's
   number, source (`text` or `ocr`), rotation and confidence.
5. Four pages run at a time, in sequential chunks, with progress reported after each chunk. A
   page that fails is recorded in `Report::failed` and keeps its slot as an empty page, so page
   numbers never shift and a partial text, Markdown or JSON document is still readable. A
   searchable PDF is the exception: it fails with a message naming the missing page instead of
   writing a PDF that has silently lost one.

### Arabic: the layer is refused on purpose

Measured on a real Arabic PDF: `txtwrite` returns each line with the words in visual order,
while Tesseract on the raster returns them in logical order. `auto` therefore recognises a page
whose text is more than 5% right-to-left instead of reusing its layer; `--text-layer always`
reuses it anyway, and `never` recognises every page. `always` relaxes the direction rule only:
a layer with no words in it is never reused, because copying it would turn a scanned page into
a blank one. This is a deliberate quality decision, not
a missing feature, and it is stated at the top of the module.

### Verified end to end, on a real 4-page mixed document

Pages 1–2 digital, pages 3–4 a scan with Arabic and English, page 4 rotated 90°:

- `--to txt`: 4 pages, 3 form feeds, pages 1–2 taken from the layer, pages 3–4 recognised,
  page 4 reported as rotation 90, mean confidence 92.0 and 91.8.
- `--pages 3-4`: only those pages, numbered 3 and 4; the JSON lists source `ocr` for both.
- `--to pdf`: a 4-page PDF whose page 4 text layer can be read back with `txtwrite`.
- `--pages 9-10` on that 4-page file: `unsupported: page range 9-10 is outside 1-4`, not a
  silent conversion of the wrong page.
- A single image goes through the same reader: on the upright Arabic page `to=txt` returns the
  text in logical order, and `--rotate auto` reports 180 and 270 for the two rotated fixtures
  and returns the same upright text with mean confidence 92.9.

Arabic output keeps its logical order (`بسم الله الرحمن الرحيم`, `وزارة التربية والتعليم`), and
`normalize()` never touches Arabic letters, harakat, tatweel or Arabic-Indic digits — it only
collapses whitespace and drops control characters and the BOM.

### Tests

`crates/core/src/ocr.rs` carries 8 unit tests (orientation snapping, layer trust, OSD parsing,
range parsing, assembly in all three text formats, normalisation, confidence). The workspace
suite is 108 lib tests plus 4 + 1 + 3 + 2 integration tests. `crates/core/tests/ocr_pages.rs`
builds a three-page digital PDF with Ghostscript and asserts that each page keeps its own layer
(`recognised == 0`), that the pages stay in order with one form feed between them, that a window
reads only the pages it names, and that a window starting past the last page fails. It skips
with a message when Ghostscript is absent, like the packaged-engine checks.

### Limits, stated plainly

- A searchable **Arabic** PDF is searchable, but its embedded text layer is written by Tesseract
  in visual order, so copy-paste from the result reads reversed. The text file and the Markdown
  are in logical order; the PDF layer is Tesseract's, not ours.
- Accuracy on the fixture was good, not perfect: the date line came back as `2026][121[06` and
  an em dash as `[]`. Every page reports its mean confidence so a caller can tell.
- `Op::parse` used to default `lang` to `eng` while the tool definition advertised `ara+eng`, so
  a caller that omitted `lang` silently got English only. Both now default to `ara+eng`; pass
  `--lang eng` for an English-only document.

## 10. Both repositories, checked rather than assumed (2026-12)

| Claim | Evidence |
|-------|----------|
| Desktop tree is `origin/main` plus this branch | `git status -sb`: `engines-self-contained` ahead of `origin/engines-self-contained`, base `6605f02` |
| Android tree is clean at `741af11` | `git -C android status --short` lists only deleted `release/*` binaries, no source change |
| v0.3.5 desktop release carries every package the manifest names | `gh release view v0.3.5`: AppImage aarch64/amd64, DMG arm64/x64, `x64-setup.exe`, four sums files, the manifests tarball |
| The Android manifest's SHA-256 is the published APK | `SHA256SUMS.txt` from the v1.3.0 release: `25620bd7…cbfbc` for `zeidex-convert-v1.3.0.apk`, identical to `android/updates/manifest.json` |
| Both update paths resolve | `zeidexsoft.com/updates/manifest.json` with a fallback to `packaging/updates/manifest.json`, which exists and lists all six desktop packages |
| Android tree has no committed local state | `git ls-files` finds no `local.properties`, `*.jks` or `*.keystore`; `gradle-wrapper.properties` points at `services.gradle.org/distributions/gradle-8.10.2-bin.zip` |

An earlier note in this file claimed the Android tree had a committed `local.properties` and a
wrapper pointing at a local Gradle install. Neither is true at `741af11`: both were checked with
`git ls-files` and by reading `gradle-wrapper.properties`, and the claim is withdrawn.

### Open

- **Android has no OCR.** `grep -rn "tesseract|mlkit|ocr" android/app/src/main` returns nothing:
  the phone app cannot recognise a scanned page at all, while the desktop app now can. Adding it
  means bundling Tesseract data for `ara` (about 10 MB) or accepting a Play Services dependency;
  both are product decisions, not a patch.
- **`android/release/` tracks 22 MB of binaries** (four APKs, two launch videos) and the worktree
  has uncommitted deletions for `zeidex-convert-latest.apk`, `zeidex-convert-v1.2.0.apk` and both
  videos. Removing them shrinks the repository but changes what is published from it; the
  deletions were left uncommitted for the owner to decide.
- **`signature` in the update manifests is not a signature.** It repeats the certificate's
  SHA-256, which says nothing about the file it is attached to. `update.rs` documents that no
  verifier ships and only the file's own SHA-256 is checked, so the field must not be presented
  as a verified signature until a real one is produced and checked.
- **Windows packages are cross-built from Linux here.** That proves they compile and pack; only
  `packaging/windows/smoke-install.ps1` on a real Windows runner proves they install, launch and
  uninstall, and it needs the uploaded artifact to do so.
