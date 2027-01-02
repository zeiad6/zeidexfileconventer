# ADR 0001 — Browser-drag downloads: manual hops, public-IP policy, pinned DNS

Context: `curl -fsSL` followed redirects anywhere (loopback/private SSRF by
drag), accepted credential URLs, and piped stderr without draining it
(potential deadlock). The download must stay curl-based (core has no TLS
stack and must stay dependency-free) and user-initiated.

Decision (`crates/core/src/download_policy.rs` + `fetch_dragged_url`):
manual redirect following (≤5 hops); each hop validated before connecting —
http/https only, no credentials, localhost/non-public literals refused,
domain answers must all be public and are pinned with `curl --resolve`
(anti-rebinding), https→http downgrade refused, `--noproxy '*'`; stderr
drained on a thread; 512 MiB / 600 s caps retained; exclusive temp files.

Trade-offs: loopback dev-server drags no longer work (security over that
convenience); a domain that resolves to any private address is refused
whole. Alternative considered: check-then-`curl -L` without pinning —
rejected, it leaves the rebinding window open.
