# ADR 0002 — Archive budgets enforced before extraction, per layer

Context: `archive_guard` validated the extracted tree after the fact
(200k entries / 16 GiB). A decompression bomb therefore filled the disk
before the guard could refuse it.

Decision: `Step::ArchivePreflight` runs `7z l -slt` immediately before each
extraction step and parses the listing (`parse_7z_listing`): path/link
containment, entry count, summed declared sizes against the same budgets,
unknown sizes refused. Layered archives (`.tar.gz`) preflight twice — the
outer listing bounds the `.tar`, the inner bounds the real files. The
post-extraction tree walk stays as defense-in-depth.

Trade-offs: a hostile archive with one traversal entry is now refused
whole instead of partially extracted (encoded in
`crates/core/tests/extract_safety.rs`); listings are capped at 128 MiB of
output. Real-engine smoke caught p7zip's empty `Symbolic Link =` fields —
only non-empty targets count as links.
