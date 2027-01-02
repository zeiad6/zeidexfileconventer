# Porting notes — reference discovery and Rust conversion inventory

## Reference project

**REFERENCE: NONE-FOUND.** The 2027-01-02 discovery pass searched README
(EN/AR), `docs/`, `AGENTS.md`, `CONTRIBUTING.md`, Cargo/npm manifests,
packaging scripts, CI workflows, and git remotes/log for any original,
upstream, port-of, or fork relationship. None is claimed anywhere; all
"upstream" mentions concern third-party dependencies/vendors. The sandbox
checkout is shallow (1 commit), which bounds the history evidence
available. Conclusion: Zeidex Convert is treated as an original codebase;
its own tests/docs/observed behavior are the specification. Reference
parity is **NOT VERIFIABLE** and no parity is claimed. No reference remote
was added and no unrelated history was merged.

## What is Rust, what is not (and why)

| Component | Language | Disposition |
|---|---|---|
| `crates/core` (formats, ops, planner, runner, guards, subtitle/ICO/PDF builders, download policy, update parser, Ed25519 verifier) | Rust, zero deps | Product core. All conversion planning/execution logic lives here. |
| `crates/cli` | Rust | CLI shell over core. |
| `crates/localdrop` | Rust (`ring`, `qrcode`) | Encrypted LAN transfer; separate workspace on purpose. |
| `app/src-tauri` backend | Rust (Tauri 2) | Windows/hooks/IPC/engine downloads. |
| `app/src` frontend | TypeScript/React | **JUSTIFIED-EXCEPTION**: Tauri's webview UI is framework-mandated; the frontend renders/interacts, all file work is IPC into Rust core. The product is therefore not "100% Rust" and is not described as such. |
| `android/` | Kotlin/Compose (submodule) | **JUSTIFIED-EXCEPTION**: separate mobile app, own toolchain; uninitialized in this pass, pointer untouched. |
| `packaging/*.sh`, `*.ps1`, NSIS hooks, `smoke.sh` | Shell/PowerShell/NSIS | **KEEP-AS-SCRIPT**: build/packaging/CI-time only; the shipped binary never invokes them. `fetch-engines.sh` verifies pinned SHA-256s the same way `verify-checksums.sh` does (both refuse mismatches). |
| `packaging/engines.json`, `packaging/updates/manifest.json`, `tauri.conf.json` | JSON | **DECLARATIVE/ASSET**: pinned download specs, release manifest, app config. |
| `app/src/styles.css`, icons, `docs/assets` | CSS/SVG/PNG | **DECLARATIVE/ASSET**. `docs/assets/make-demo.py` is **FIXTURE/TEST** tooling (regenerates the demo gif), never shipped runtime. |
| FFmpeg, libvips, 7-Zip, Ghostscript, qpdf, pandoc, LibreOffice, Tesseract, ExifTool, whisper.cpp, rembg, zbar/qrencode | C/C++/Rust binaries | **VENDORED/THIRD-PARTY**: invoked as subprocesses with argument vectors. Reimplementing them in Rust to claim purity would be worse engineering; the app's contract is to locate, version-check by probing, invoke safely, and report missing engines honestly. Licenses/notices ship in the bundle (see `crates/core/tests/bundle.rs`). |

No Python/Node/shell runtime is required for core conversions. The only
runtime subprocesses for downloads are the OS `curl` (engine downloads and
drag downloads) — a deliberate choice that keeps the core free of any
networking crate and preserves the offline guarantee tested by
`crates/core/tests/offline.rs`.

## Intentional behavior differences introduced by this pass

1. **Hostile archives are refused whole.** An archive whose listing contains
   traversal paths or escaping links now fails preflight instead of
   extracting the innocent entries. Safer; the integration test encodes
   both acceptable outcomes and asserts no escape either way.
2. **Drag downloads refuse local-network destinations** (including
   loopback dev servers). This is a deliberate security narrowing of
   `curl -fsSL` any-http behavior; public http/https downloads, redirects,
   and the 512 MiB cap are preserved.
3. **Duplicate scanning ignores symlinks inside the selection.** Ranked
   duplicates through links were phantom copies (162 reported for 3 real
   files in the repro). Explicitly dropped top-level links still work once.
4. **Rename detects dangling symlinks as occupants** and reports stranded
   temp files on failed rollback, where it previously overwrote or stayed
   silent.

## Unresolved/external

- Authenticated desktop updates need release signing infrastructure
  (key custody, canonical payload, signed manifest fields) — see
  `docs/SECURITY.md`. The standalone verifier is tested but intentionally
  unwired; no keys were invented.
- Android and LocalDrop could not be built here (environment); their
  status is UNVERIFIED in the completeness matrix, not silently dropped.
