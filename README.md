<p align="center">
  <img src="docs/assets/banner.svg" alt="Zeidex Convert — محوّل ملفات محلي لـ Windows و macOS و Linux و Android" width="100%">
</p>

<p align="center">
  <a href="https://github.com/zeiad6/zeidexfileconventer/releases/latest"><img alt="latest release" src="https://img.shields.io/github/v/release/zeiad6/zeidexfileconventer?style=flat-square&color=f07b1d"></a>
  <a href="LICENSE"><img alt="license MIT" src="https://img.shields.io/badge/license-MIT-2f8f4e?style=flat-square"></a>
  <img alt="platforms" src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-1d1b19?style=flat-square">
  <a href="https://github.com/zeiad6/zeidexfileconventer/actions/workflows/build.yml"><img alt="build" src="https://github.com/zeiad6/zeidexfileconventer/actions/workflows/build.yml/badge.svg"></a>
</p>

<p align="center">
  <b>حوّل أي ملف، على جهازك، دون رفع.</b><br>
  اسحب ملفاً، اضغط <kbd>Shift</kbd>، وأفلته على الصيغة التي تريدها.
</p>

---

## ما هو؟

**Zeidex Convert** محوّل ملفات ومعالج وسائط يعمل **بالكامل دون إنترنت**. لا حساب، ولا سحابة، ولا طابور انتظار: الملف يُقرأ من قرصك ويُكتب على قرصك، والبرنامج يعمل حتى لو فصلت الشبكة.

النسخة المكتبية مكتوبة بـ **Rust + Tauri 2** وواجهتها **React 19 + TypeScript + Tailwind v4**، والنسخة الجوالة بـ **Kotlin + Jetpack Compose**. المحرّكات الثقيلة (FFmpeg، libvips، qpdf، Pandoc، 7-Zip، Tesseract) تعمل محلياً.

<p align="center">
  <img src="docs/assets/demo.gif" alt="عرض متحرك: العجلة، الخصوصية، وحزم التثبيت" width="820">
  <br>
  <a href="docs/assets/demo.mp4">▶ تشغيل الفيديو بجودة كاملة (MP4)</a>
</p>

## العجلة

<p align="center">
  <img src="docs/assets/wheel.svg" alt="عجلة الصيغ: اسحب ملفاً واضغط Shift وأفلته على الصيغة" width="720">
</p>

ملف واحد، عشرات الصيغ. عند سحب ملف مع إبقاء <kbd>Shift</kbd> مضغوطاً تدور حوله حلقة من الأهداف؛ أفلته على الهدف ليبدأ التحويل فوراً، مع معاينة مباشرة للنتيجة. العجلة نافذة شفافة دائماً في الأعلى، فلا تحتاج إلى فتح التطبيق لكل ملف.

## المزايا

| | الميزة |
|---|---|
| 🎯 | **العجلة**: تحويل بالسحب والإفلات إلى 40+ صيغة بضغطة واحدة |
| 🖼️ | **الصور**: JPEG، PNG، WebP، AVIF، HEIC، TIFF، GIF، BMP، SVG، ICO، PDF، مع قصّ بنِسب جاهزة وإزالة EXIF |
| 🎬 | **الفيديو**: MP4، MKV، WebM، MOV، AVI، GIF، MP3، M4A، WAV؛ ضغط، قصّ، تسريع، تدوير، دمج |
| 📄 | **المستندات**: DOCX/ODT → PDF، PDF → DOCX، PDF → صور، دمج وتقسيم وترتيب صفحات PDF، وMarkdown/HTML/EPUB/DOCX عبر Pandoc. مسارات PDF ↔ Office تحتاج LibreOffice مكتملاً (Writer/Impress)؛ و**PDF → XLSX غير مدعوم** لأن LibreOffice لا يملك مرشّح استيراد PDF إلى Calc، فيُرفض الطلب برسالة واضحة بدل إنتاج ملف مضلّل |
| 🔎 | **التعرّف على النص (OCR)**: صفحة بصفحة من PDF ممسوح أو صورة إلى PDF قابل للبحث أو نص أو Markdown أو JSON، بالعربية والإنجليزية؛ طبقة النص الموثوقة (اليسرى الاتجاه) تُعاد استخدامها، أما طبقات RTL أو غير الموثوقة فتُعترف بـTesseract بدل نسخها، و`--pages 3-4` يقرأ نطاقاً فقط؛ مخرجات JSON تتضمن المحرك واللغة وأسطراً مع مواضعها وثقتها (راجع [`docs/OCR_ARCHITECTURE.md`](docs/OCR_ARCHITECTURE.md)) |
| ✍️ | **الترجمة النصية**: SRT ↔ VTT ↔ ASS، تفريغ صوتي محلي عبر whisper.cpp |
| 🔐 | **الخصوصية**: لا رفع، لا تتبّع، إزالة بيانات GPS والبيانات الوصفية اختيارياً |
| 🧹 | **الحذف الآمن**: Shredder بمرور واحد أو عدة مرورات للملفات الحساسة |
| 📡 | **LocalDrop**: إرسال الملفات من الحاسوب إلى الهاتف على نفس شبكة Wi-Fi عبر QR، دون سحابة |
| 👀 | **مجلدات المراقبة**: حوّل كل ما يصل إلى مجلد تختاره تلقائياً |
| 🪟 | **نافذة كاملة**: شريط عنوان بأزرار الإغلاق والتصغير والتكبير، وشريط جانبي ثابت لا ينزل مع التمرير، وتخطيط يتكيّف مع كل حجم نافذة |
| 🎛️ | **عجلة أصغر** (380px) تختفي تلقائياً بعد 4 ثوانٍ من عدم التحرك، مع انتقالات سلسة |
| 🌍 | **عربي وإنجليزي** بواجهة RTL كاملة، ووضع فاتح وداكن، وأيقونة درج وكرة عائمة مخفيتان افتراضياً وتُفعَّلان من الإعدادات |

## التثبيت

### أسرع طريقة على لينكس

```bash
curl -fsSL https://raw.githubusercontent.com/zeiad6/zeidexfileconventer/main/packaging/linux/install.sh | sh
```

ينزّل سكربت التثبيت حزمة AppImage الواحدة إلى `~/.local`، ويتحقّق من SHA-256، ويضيف أيقونة ومدخلاً في قائمة التطبيقات — **دون `sudo` ودون أي طلب صلاحيات إدارية**. للإزالة: `sh install.sh --uninstall`.

### الملفات لكل نظام

| النظام | الملف | ملاحظات |
|---|---|---|
| **لينكس (x64 وarm64)** | `*.AppImage` | حزمة واحدة لكل التوزيعات، وواحدة لكل معمارية لأن المحرّكات المضمّنة معمارية. التثبيت بسطر واحد دون صلاحيات إدارية. مبنية على Ubuntu 22.04 (glibc 2.35): Debian 12+، Ubuntu 22.04+، Fedora 36+، Mint 21+، openSUSE 15.5+ |
| **Windows 10/11** | `*-setup.exe` | مثبّت واحد للمستخدم الحالي (بلا UAC)، عربي/إنجليزي. يستخدم WebView2 الموجود في Windows 11 وWindows 10 المحدّث، وينزّل مثبّت Microsoft الرسمي تلقائياً إن كان غائباً |
| **macOS 11+** | `*.dmg` | ملف واحد لكل معمارية (Apple Silicon أو Intel) لأن المحرّكات المضمّنة معمارية. غير موقّع: نقر يمين ← Open |
| **Android 8+** | `*.apk` | من [إصدارات مستودع أندرويد](https://github.com/zeiad6/zeidex-convert-android/releases) |

كل حزمة مكتفية: FFmpeg وFFprobe و7-Zip وPandoc وrhwp وqpdf وGhostscript مضمّنة داخلها، ويستخدم تحويل الصور FFmpeg المضمّن تلقائياً عند غياب libvips. توزيعات musl مثل Alpine تبني من المصدر.

مسارات PDF → DOCX/PPTX وكل تحويلات Office تحتاج LibreOffice بالمكوّن المطابق: حزمة Windows تحمله كاملاً، وعلى لينكس/ماك يُثبَّت من لوحة المحرّكات. عند غيابه يفشل الطلب برسالة `office_component_missing` تسمّي المكوّن الناقص، لا برسالة عامة. وPDF → XLSX مرفوض عمداً في كل الأنظمة: LibreOffice يسجّل `writer_pdf_import` و`impress_pdf_import` و`draw_pdf_import` ولا يسجّل `calc_pdf_import`، فلا يوجد ما يحوّل PDF إلى جدول.

للتحقّق من أي تنزيل: ضع `SHA256SUMS-<النظام>.txt` بجانب الحزمة ثم `sha256sum -c` (وعلى macOS: `shasum -a 256 -c`)، أو استخدم `bash packaging/verify-checksums.sh SHA256SUMS-linux-x64.txt .` للتحقّق من مجلد كامل. الأسطر تحمل اسم الملف نفسه الذي يخدمه GitHub (النقاط بدل المسافات)، فتظهر `OK` عند سلامة التنزيل. ويرفض السكربت أي ملف ناقص أو معدّل ويخرج بالرمز 1.

> تستخدم حزم AppImage الآن وقت تشغيل Type-2 ثابتاً، فتعمل مباشرة على التوزيعات الحديثة (Ubuntu 22.04+ وFedora 36+) دون الحاجة إلى تثبيت `libfuse2` يدوياً.

## البناء من المصدر

```bash
# المتطلّبات: Rust 1.80+، Node 22+، واعتماديات Tauri (webkit2gtk-4.1 على لينكس)
git clone https://github.com/zeiad6/zeidexfileconventer.git
cd zeidexfileconventer
```

### 1) جلب المحرّكات (الوضع الكامل أو الخفيف)

```bash
# لينكس وماك — الوضع الكامل (Full)
bash packaging/fetch-engines.sh --profile full

# لينكس وماك — الوضع الخفيف (Lite: FFmpeg + libvips + 7-Zip فقط)
bash packaging/fetch-engines.sh --profile lite
```

```powershell
# ويندوز — الوضع الكامل (Full)
./packaging/fetch-engines.ps1 -Profile full

# ويندوز — الوضع الخفيف (Lite)
./packaging/fetch-engines.ps1 -Profile lite
```

### 2) بناء الواجهة والتطبيق وسطر الأوامر

```bash
# بناء واجهة React + TypeScript
cd app
npm ci
npm run build
cd ..

# بناء أداة سطر الأوامر
cargo build --release -p zeidex-cli

# بناء الحزم المكتبية (Tauri)
cd app
npx tauri build
```

### 3) تشغيل الاختبارات

```bash
# اختبارات النواة وسطر الأوامر (Rust)
cargo test --workspace

# اختبارات حاوية Tauri
cargo test --manifest-path app/src-tauri/Cargo.toml

# اختبارات الواجهة (Vitest + TypeScript)
cd app
npm test
npx tsc --noEmit
cd ..

# اختبارات تطبيق أندرويد وفحص lint وبناء APK تجريبي
cd android
./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug --no-daemon
```

### 4) اختبار التثبيت والتشغيل على Windows

بناء الحزمة على لينكس يثبت أنها تُجمَّع وتُحزَّم، ولا يثبت أنها تُثبَّت أو تعمل. على جهاز Windows حقيقي:

```powershell
pwsh packaging/windows/smoke-install.ps1 -Setup "app/src-tauri/target/release/bundle/nsis/Zeidex Convert_0.3.5_x64-setup.exe"
```

يثبّت الحزمة بصمت، ويتحقّق من وجود التطبيق ومن فكّ `engines.7z` أثناء التثبيت، ويشغّل `ffmpeg.exe` المضمّن ويقرأ إصداره (وجود الملف ليس دليلاً على أنه يعمل)، ثم يفتح التطبيق وينتظر أول نافذة، ويغلقه، ويزيل التثبيت، ويفشل إن بقيت ملفات. أي خلل يخرج بالرمز 1 مع سطر `FAIL:`. وهذا هو نفس الاختبار الذي يشغّله `windows-install-smoke` في CI على حزمة الـ artifact نفسها.

## المعمار

```
crates/core      النواة: التخطيط والتنفيذ والتحقق، بلا أي تبعية خارجية
crates/cli       سطر الأوامر zeidex-convert (doctor، convert، watch، update)
crates/localdrop نقل الملفات على الشبكة المحلية
app/src-tauri    تطبيق Tauri: الأوامر، النوافذ، عجلة السحب
app/src          واجهة React 19 + TypeScript + Tailwind v4
android/         تطبيق أندرويد Kotlin + Compose (مستودع فرعي)
packaging/       المحرّكات، حزم لينكس، Flatpak، سجل التحديثات
```

## الخصوصية

- لا يفتح التطبيق أي اتصال شبكي من تلقاء نفسه: لا فحص تحديثات، ولا تحليلات، ولا تتبّع، ولا معرّفات. الشبكة تُستخدم فقط في ثلاثة أفعال يطلبها المستخدم صراحةً: تثبيت محرك من لوحة المحرّكات، وإفلات رابط ملف من المتصفح ليُنزَّل، وLocalDrop على شبكتك المحلية.
- إزالة EXIF/GPS خيار صريح في كل تحويل صور.
- لا يوجد تحديث تلقائي في هذا البناء. تحقّق من أي تنزيل يدوي بمقارنته بـ SHA-256 المنشور في `SHA256SUMS-*.txt`. البيان الحالي لا يحمل حقلي `signature` و`signing_key_id` على أي حزمة، والمحلّل يتعامل معهما (لو وُجدا) كبيانات تعريفية فقط: هذا البناء لا يتحقق من أي توقيع ناشر ولا يقدّمه كضمان أمني.

- تحديثات أندرويد تُقبل فقط إذا طابق الملف SHA-256 **وشهادة توقيع APK** المثبّتة في التطبيق وفي النسخة الحالية. على سطح المكتب لا يوجد تحقق Ed25519 مدمج في التحديثات: يعرض `zeidex-convert update` البيان المضمّن وقت البناء افتراضيًا دون تنزيل، ويمكنه بعلم `--manifest PATH` عرض ملف خارجي يحدده المستخدم صراحةً مع وسمه «خارجي/غير مُتحقَّق منه» — ولا يقرأ أي بيان من مجلد العمل ضمنيًا — ولا يوجد `--verify` ولا `RELEASE_SIGNING_KEYS` ولا حالة **checksum-only**؛ وحدة `ed25519.rs` قائمة كمحقّق مستقل مُختبَر لكن أي مسار إنتاج في التحديث/CLI لا يستدعيها. أي حقل `signature` لو وُجد يُطبع كمعلومة غير مُتحقَّق منها. التفاصيل في [`docs/AUDIT.md`](docs/AUDIT.md).

## المطوّر

<table>
  <tr>
    <td width="96" align="center">
      <img src="docs/assets/logo.svg" width="72" height="72" alt="Zeidexsoft">
    </td>
    <td>
      <b>Zeidexsoft</b> — تطوير تطبيقات محلية سريعة تحترم الخصوصية.<br>
      المطوّر: <a href="https://github.com/zeiad6">@zeiad6</a> · الموقع: <a href="https://zeidexsoft.com">zeidexsoft.com</a> · بطاقة المطوّر: <a href="https://zeidexlink.zeidexsoft.com/zeidex">zeidexlink.zeidexsoft.com/zeidex</a>
    </td>
  </tr>
</table>

للدعم أو الاقتراحات: افتح [issue](https://github.com/zeiad6/zeidexfileconventer/issues) أو راسل المطوّر عبر [بطاقة المطوّر](https://zeidexlink.zeidexsoft.com/zeidex).

## الرخصة

[MIT](LICENSE) © 2026 Zeidexsoft. الكود مفتوح المصدر ومتاح للاستخدام التجاري والبيع داخل منتجك، مع الإبقاء على نص الترخيص. لا تُقدَّم أي ضمانات.

---

# English

<p align="center">
  <b>Convert anything, on your own machine.</b><br>
  Drag a file, hold <kbd>Shift</kbd>, drop it on the format you want.
</p>

**Zeidex Convert** is a fully offline file converter and media processor for **Windows, macOS, Linux and Android**. Files are read from your disk and written to your disk — no uploads, no accounts, no queue. The desktop app is **Rust + Tauri 2** with a **React 19 / TypeScript / Tailwind v4** interface; the Android app is **Kotlin + Jetpack Compose**. FFmpeg, libvips, qpdf, Pandoc, 7-Zip, Ghostscript and Tesseract do the work locally.

## Install

```bash
# Linux: one AppImage for every distribution, installed per-user with no sudo
curl -fsSL https://raw.githubusercontent.com/zeiad6/zeidexfileconventer/main/packaging/linux/install.sh | sh
```

One package per platform: **Linux** (`.AppImage` for x64 or arm64, matching the machine, installed into `~/.local` — no administrator prompt), **Windows** (`*-setup.exe`, per-user, no UAC), **macOS** (one DMG per Apple chip, unsigned — right-click → Open) and **Android** (APK from the [Android repository releases](https://github.com/zeiad6/zeidex-convert-android/releases)).

On Windows the installer uses the WebView2 runtime that ships with Windows 11 and updated Windows 10, and fetches Microsoft's official bootstrapper if it is missing — that is the one component the setup does not carry itself. Every conversion engine travels inside the package.

Every package is self-contained: FFmpeg, FFprobe, 7-Zip, Pandoc, rhwp, qpdf, Ghostscript, libvips, Tesseract (English + Arabic), qrencode, ExifTool, ZBar, whisper.cpp with its tiny model, Real-ESRGAN with its networks and rembg's U²-Net model travel inside it, and image conversion automatically falls back to the bundled FFmpeg when libvips is not installed. The Windows setup also carries LibreOffice and Calibre, so Word/Excel/PowerPoint and ebook conversions work on a machine that never installed either — that was the reported `LibreOffice not found` failure. They arrive as the official MSIs (356 MiB + 278 MiB), unpacked at build time and trimmed of UI-only payload — help pages, icon themes and all but the English and Arabic spelling dictionaries — which keeps the staged tree near 1 GB instead of 1.6 GB. Because NSIS cannot compile an installer whose data block passes 2 GB, the staged engines travel as one solid `engines.7z` beside the bundled `7z.exe`, and an install hook unpacks it into `engines/` before the setup finishes. On Linux and macOS those two stay an optional one-command install from the Engines panel, because their Unix archives are 300–400 MB and are not relocatable without a real install. The app never downloads anything by itself. The AppImage is built on Ubuntu 22.04, so it inherits glibc 2.35 and starts on Debian 12+, Ubuntu 22.04+, Fedora 36+, Mint 21+ and openSUSE 15.5+; musl distributions build from source.

To verify a download, put `SHA256SUMS-<platform>.txt` beside the installer and run `sha256sum -c` (`shasum -a 256 -c` on macOS), or point `bash packaging/verify-checksums.sh SHA256SUMS-linux-x64.txt .` at the whole directory. Each line carries the same dotted name GitHub serves, so an intact download prints `OK`; the script exits 1 on a missing or modified file.

PDF → DOCX/PPTX and every office route need the matching LibreOffice component. The Windows setup carries a full LibreOffice; on Linux and macOS it is a one-command install from the Engines panel. When the component is absent the job fails with an `office_component_missing` diagnosis naming it, not a generic error. PDF → XLSX is deliberately absent on every platform: LibreOffice ships `writer_pdf_import`, `impress_pdf_import` and `draw_pdf_import`, but no `calc_pdf_import`, so there is nothing that could turn a PDF into a spreadsheet.

## Build

```bash
# Prerequisites: Rust 1.80+, Node 22+, and Tauri system deps (webkit2gtk-4.1 on Linux)
git clone https://github.com/zeiad6/zeidexfileconventer.git
cd zeidexfileconventer
```

### 1) Fetch Engines (Full or Lite profile)

```bash
# Linux / macOS — Full profile (all bundled engines)
bash packaging/fetch-engines.sh --profile full

# Linux / macOS — Lite profile (FFmpeg + libvips + 7-Zip only; optional engines downloadable in-app)
bash packaging/fetch-engines.sh --profile lite
```

```powershell
# Windows — Full profile
./packaging/fetch-engines.ps1 -Profile full

# Windows — Lite profile
./packaging/fetch-engines.ps1 -Profile lite
```

### 2) Build UI, CLI, and Desktop Bundles

```bash
# Build the React + TypeScript frontend
cd app
npm ci
npm run build
cd ..

# Build the headless CLI
cargo build --release -p zeidex-cli

# Build the Tauri desktop installer / AppImage / DMG
cd app
npx tauri build
```

### 3) Run Tests

```bash
# Core + CLI tests (zero-dependency, offline)
cargo test --workspace

# Tauri backend tests
cargo test --manifest-path app/src-tauri/Cargo.toml

# Frontend unit & typecheck suites
cd app
npm test
npx tsc --noEmit
cd ..

# Android unit tests, lint and debug APK
cd android
./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug --no-daemon
```

### 4) Verify the Windows install (real Windows only)

Building the setup on Linux proves it compiles and packs; it does not prove it installs or runs. On a real Windows machine:

```powershell
pwsh packaging/windows/smoke-install.ps1 -Setup "app/src-tauri/target/release/bundle/nsis/Zeidex Convert_0.3.5_x64-setup.exe"
```

It installs silently, checks the app and the unpacked `engines.7z` are on disk, runs the bundled `ffmpeg.exe` and reads its version (a file on disk is not a working engine), starts the app and waits for its first window, stops it, uninstalls and fails if anything is left behind. Any failure exits 1 with a `FAIL:` line. CI's `windows-install-smoke` job runs the same script against the uploaded artifact.

## Update verification

Updates are described by one schema-v1 manifest (`packaging/updates/manifest.json`, kept byte-identical in `android/updates/manifest.json`):

```bash
# List the bundled manifest: packages, versions, digests and URLs (no download, no --verify)
cargo run -p zeidex-cli -- update
```

The desktop parser (`crates/core/src/update.rs`) is a hand-rolled schema-v1 substring parser: it
requires the v1 array markers and, per package, an `https://` URL without spaces/control
characters, a 64-hex digest, first-wins duplicate ids and paired signature fields when present;
unknown keys and invalid entries are ignored. A SHA-256 digest detects corruption but does not
prove who wrote the manifest, and this build integrates no Ed25519 publisher verification: there
is no `RELEASE_SIGNING_KEYS`, `verify_signature` or canonical signing payload in `update.rs`, no
`--verify` CLI verification and no `checksum-only` status. `update` lists the compile-time bundled
manifest by default; `update --manifest PATH` can list an explicitly supplied local file but labels
it **external/unverified** and never reads a manifest implicitly from the current directory.
(`crates/core/src/ed25519.rs` is a standalone, tested std-only verifier that no production
update/CLI path calls; any `signature` field is printed by `update` only as informational, not
verified.) The Android updater verifies SHA-256 and requires the downloaded APK's signing
certificate to match both the compiled official certificate pin and the installed app's certificate
before allowing installation. The primary `zeidexsoft.com` manifest path still needs hosting that
serves JSON instead of the site's SPA shell; the Android client detects the non-JSON response and
falls back to the raw GitHub manifest, while the desktop CLI fetches nothing and lists the bundled
manifest by default.

## Why it exists

It is a clean-room rebuild of the idea behind Tangerine File Converter — a macOS-only app — extended with PDF↔DOCX, subtitle conversion, EXIF stripping, LocalDrop phone transfer, watch folders, and a CLI. No Tangerine binary was decompiled: only public store and website material was used, and the specification is in [`specs/tangerine_reverse_spec.md`](specs/tangerine_reverse_spec.md).

## Features

- **The wheel** — drop a file on 40+ format targets without opening the app; the ring appears while Shift is held.
- **Images** — JPEG, PNG, WebP, AVIF, HEIC, TIFF, GIF, BMP, SVG, ICO and PDF, with aspect crops, resolution presets and lossless EXIF removal.
- **Video and audio** — MP4, MKV, WebM, MOV, AVI, GIF, MP3, M4A, WAV; compress, trim, speed, rotate, join.
- **Documents** — DOCX/ODT → PDF and PDF → DOCX, PDF → images, merge/split/reorder/rotate PDFs, plus Markdown, HTML, EPUB and DOCX through Pandoc. PDF ↔ Office routes need a full LibreOffice with the matching component (Writer/Impress); **PDF → XLSX is not offered** — LibreOffice registers no Calc PDF-import filter, so the request is refused with a clear message instead of writing a mislabeled file.
- **OCR** — a scanned PDF (or a single image) becomes a searchable PDF, text, Markdown or JSON in Arabic and English, page by page: a trustworthy (left-to-right) text layer is reused, while RTL or otherwise untrusted layers are re-recognised with Tesseract instead of copied, a page that fails stays blank instead of failing the document, and `--pages 3-4` reads a window. JSON output includes the engine, language and line boxes with confidence; the current Tesseract-only scope and planned multi-engine work are documented in [`docs/OCR_ARCHITECTURE.md`](docs/OCR_ARCHITECTURE.md).
- **Subtitles** — SRT ↔ VTT ↔ ASS, plus local transcription with whisper.cpp.
- **Privacy** — no uploads, no telemetry, optional GPS and metadata stripping.
- **Shredder** — single or multi-pass secure delete.
- **LocalDrop** — send files from the desktop to your phone over the local network with a QR pair, never through a server.
- **Watch folders**, recipes, batch rename, and a floating shelf for staging files.
- **A proper window**: a full-width title bar with close/minimize/maximize, a sidebar that stays put while content scrolls, and a layout that adapts to any window size.
- **A smaller wheel** (380 px) that fades out after 4 seconds without a choice, with tray-icon visibility in settings.
- **Arabic and English** with full RTL, light and dark themes.

## Layout

```
crates/core      planning, execution and verification; zero external dependencies
crates/cli       zeidex-convert (doctor, convert, watch, update)
crates/localdrop LAN transfer between the desktop app and Android
app/src-tauri    Tauri commands, windows, the drag wheel
app/src          React 19 + TypeScript + Tailwind v4
android/         Kotlin + Compose app (git submodule)
packaging/       engines, Linux packaging, Flatpak, update registry
```

## Developer

**Zeidexsoft** — fast, local-first apps that respect your privacy.
Maintainer: [@zeiad6](https://github.com/zeiad6) · Website: [zeidexsoft.com](https://zeidexsoft.com) · Developer card: [zeidexlink.zeidexsoft.com/zeidex](https://zeidexlink.zeidexsoft.com/zeidex)

## License

[MIT](LICENSE) © 2026 Zeidexsoft. Use it commercially, ship it inside a paid product, or resell it, provided the license notice is kept. No warranty.
