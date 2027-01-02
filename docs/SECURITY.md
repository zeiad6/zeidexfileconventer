# Security model

## Principles

Conversions run **offline**. The core links no networking code (enforced by
`crates/core/tests/offline.rs`). The only outbound paths are the two
user-initiated downloads below. Original files are never overwritten:
outputs are staged beside the inputs and committed without replacing
anything that exists at commit time.

## Where untrusted input enters

| Surface | Policy |
|---|---|
| Dropped/selected files | Extension-led classification; subtitle parsing is content-based and hostile-input hardened (no panics on malformed/oversized timestamps). Engines are invoked with argument vectors (no shell), stdin closed or controlled. |
| Archives | Listing preflight before extraction (`archive_guard::parse_7z_listing`): ≤200,000 entries, ≤16 GiB declared expansion, no absolute/`..`/drive paths, symlink/hardlink targets must stay inside the root, unknown expanded sizes are refused. The extracted tree is walked again before commit (links, junctions/reparse points, special files). Layered archives (`.tar.gz`…) are preflighted per layer. |
| Browser-drag URLs | `core::download_policy`: http/https only, no embedded credentials; localhost and non-public IP literals (loopback, private, link-local incl. cloud metadata `169.254.169.254`, CGNAT, documentation, benchmarking, multicast, reserved, numeric shorthand like `127.1`) refused; domains must resolve *only* to public addresses and those addresses are pinned (`curl --resolve`) against DNS-rebinding; redirects are followed manually (≤5 hops, each revalidated, https→http downgrade refused); `--noproxy '*'`; 512 MiB and 600 s caps; temp files created exclusively and removed on failure. |
| Engine/model downloads | Only specs in `packaging/engines.json` (HTTPS URL, exact size, SHA-256; `spec_is_fully_pinned` fails closed on a degraded entry). curl is restricted to HTTPS (`--proto`/`--proto-redir`), size-capped during transfer, SHA-256 verified after download **and** again immediately before extraction. Extraction happens in staging; activation is a swap with the previous engine kept as backup, so a failed install cannot corrupt a working engine. Extracted trees are validated (no links/special files, entry/byte budgets); `raw.gz` decompression is byte-capped *during* streaming. |
| Updates | Checksum-only, honestly labeled. The bundled manifest (`packaging/updates/manifest.json`) carries **no** `signature`/`signing_key_id` fields; the parser validates structure and SHA-256 (`PackageUpdate::verify_file`) and the CLI prints any signature field as informational/unverified. `crates/core/src/ed25519.rs` is a tested standalone verifier that **no production update path calls**. Wiring authenticated updates requires, as external release infrastructure: a real Ed25519 release key (public half pinned in the app), a canonical signed payload definition, and signatures emitted by the release process. Until then, do not describe desktop updates as authenticated. (`OFFICIAL_MANIFEST_URL`/`FALLBACK_MANIFEST_URL` constants describe where a future fetcher would look; the desktop CLI lists the compile-time bundled manifest and downloads nothing.) Android updates additionally pin the APK signing-certificate SHA-256 in the app. |

## Filesystem safety

- Staging names (`.zeidex-<pid>-<counter>…`) are created **exclusively**
  (`create_dir`/`create_new`); planted files or symlinks at predictable
  staging names are refused, never followed or truncated.
- Commits claim names atomically where the platform allows (hard link for
  files; `create_dir` claim for directories). Residual: std offers no
  rename-no-replace for directories, so on Unix a rival *empty* directory
  arriving in the claim→rename gap could still be replaced — documented in
  `runner::commit_dir_no_replace`. Files are fully atomic.
- The stale-staging sweep deletes only names matching the exact staging
  shape and never follows symlinks.
- Batch rename never overwrites: every move uses `move_no_replace`, and an
  incomplete rollback reports exactly where each stranded file remains.
- Recursive scans (duplicates, drop expansion) do not follow symlinks found
  inside the selection, so cycles cannot expand and outside trees cannot be
  scanned or moved. Explicitly selected top-level links are the user's own
  choice: walked/reported once, never moved through.

## Resource limits

Extraction budgets 200k entries / 16 GiB (core) and 200k files / 6 GiB
(engine manager); drag downloads 512 MiB / 600 s; engine downloads exact
pinned size + 3600 s curl ceiling; drop expansion ≤2000 files / depth ≤8.

## Reporting

Please report vulnerabilities privately to the maintainer rather than in a
public issue. Do not attach signing keys, tokens, or private fixtures to
reports.
