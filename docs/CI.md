# CI: what each job proves

`.github/workflows/build.yml` runs on pushes to `main`/`master`, on every pull request, on `v*`
tags and on demand. The jobs below answer different questions; a green run of one is not
evidence for another.

| Job | Runner | Proves |
|-----|--------|--------|
| `core` | `ubuntu-24.04`, `windows-latest` | fmt, clippy (`-D warnings`), `cargo test --workspace`, LocalDrop fmt/clippy/tests, packaging-script syntax and checksum naming, `tsc`, `npm test`, `npm run build`. On Linux only: Tauri crate fmt/clippy/tests and `packaging/smoke.sh`, which converts real files with the system engines. |
| `security` | `ubuntu-24.04` | `cargo-audit` over the root workspace, `crates/localdrop` and `app/src-tauri` lockfiles, plus `npm audit --omit=dev --audit-level=high`. Fails on a known vulnerability; unmaintained/yanked crates are reported as warnings because no fixed release exists. |
| `linux-bundles` | `ubuntu-22.04`, `ubuntu-22.04-arm` | builds the AppImage for x64 and arm64, repacks it with the static Type‑2 runtime, re-hashes the package under the name GitHub serves, extracts the AppImage and runs `crates/core/tests/bundle.rs` against the staged engines. |
| `windows-installers` | `windows-latest` | builds the NSIS setup with the engine tree packed as `engines.7z`, re-hashes the setup under its served name, extracts the setup with the bundled 7z, unpacks `engines.7z` and runs the bundle test against that tree. On a tag, it also installs, launches and uninstalls the setup **before** uploading it or publishing the release. |
| `windows-install-smoke` | `windows-latest` | takes the uploaded setup, verifies its SHA‑256, installs it silently, checks `zeidex-app.exe`, `uninstall.exe`, the unpacked engines and a running `ffmpeg -version`, waits for the app's first window, stops it, uninstalls and fails on leftovers. Runs on PRs and tags, where the artifact exists. |
| `macos-dmg` | `macos-latest`, `macos-15-intel` | builds the app + DMG per architecture, re-hashes the DMG under its served name and runs the bundle test against `Contents/Resources`. |
| `android-apk` | `ubuntu-24.04` | builds the Android APK when the private submodule token is configured; skips with a warning otherwise. |
| `package-manifests` | `ubuntu-24.04` | on tags only: renders winget/Scoop/Homebrew manifests from the published sums. |

## The five Windows stages

These are separate facts and the project does not merge them into one claim:

1. **cross-compilation passed** — `cargo xwin build --target x86_64-pc-windows-msvc` on Linux
   (documented in `AGENTS.md`). Proves the code compiles for Windows.
2. **package built** — `windows-installers` produced `*-setup.exe` and the bundle test found
   every engine inside it.
3. **package installed** — `windows-install-smoke` ran the silent install and found the app,
   the uninstaller and the unpacked engine tree on disk.
4. **application launched** — the same job saw a window handle and the process stayed alive.
5. **conversion succeeded** — only `packaging/smoke.sh` (Linux) converts real files today.
   Windows conversions are not exercised by CI; run the app on Windows and convert a sample
   before treating a Windows build as release-ready.

Running the same install check by hand on a Windows machine:

```powershell
pwsh packaging/windows/smoke-install.ps1 -Setup "path\to\Zeidex Convert_0.3.5_x64-setup.exe"
```

## Artifacts and checksums

- Uploads are gated to pull requests and tags. They fail the run when a file is missing; there is
  no `continue-on-error` or `if-no-files-found: ignore`.
- Each packaging job re-hashes the artifact under the dotted name GitHub serves and compares it
  with the published `SHA256SUMS-*.txt` (`packaging/verify-checksums.sh`).
- `windows-install-smoke` re-verifies the downloaded artifact before touching it, so a corrupted
  upload cannot pass as a good install.

## Permissions

The workflow defaults to `contents: read`. Only the packaging jobs that publish a release
(`linux-bundles`, `windows-installers`, `macos-dmg`, `package-manifests`) request
`contents: write`, and they use it for `gh release upload` on a tag.
