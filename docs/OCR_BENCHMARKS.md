# OCR Benchmarks

Status: **not run yet**. There is no committed benchmark corpus or measured CER/WER baseline in
this repository. This file records the required methodology and the current gap; it does not
report invented numbers.

## Required corpus (to build with legally usable samples and verified ground truth)

- Arabic-only clean scans.
- English-only clean scans.
- Mixed Arabic/English paragraphs, numbers, dates, currencies and punctuation.
- Multi-page PDFs: born-digital with a text layer, scanned/image-only, and mixed per-page.
- Tables, invoices, forms and multi-column pages.
- Rotated (90/180/270), skewed and photographed pages.
- Low-resolution and noisy scans.
- Handwriting is out of scope unless a dedicated model is later tested and documented.

## Metrics to record per language and document type

- Character Error Rate (CER) and Word Error Rate (WER) after NFC-aware alignment, keeping the
  original OCR text and normalized comparison copies separate.
- Exact-line accuracy and reading-order accuracy.
- Table extraction quality where the engine supports tables.
- Per-page latency, cold-start time, peak RAM/CPU, and GPU usage where applicable.
- Runtime/model package sizes and installed-on-disk size.
- Failure rate and cancellation/timeout behavior.

Readiness checks that must pass before a model is declared usable:

- Arabic Unicode output is not reversed, stripped of diacritics, or normalized destructively.
- Mixed-direction lines keep Unicode logical order in text and structured output.
- Text-layer reuse for born-digital pages remains at least as accurate as the existing path
  and avoids unnecessary OCR.
- Offline execution works after model installation, including corrupted/missing model errors.

## Current baseline evidence

- Unit tests in `crates/core/src/ocr.rs` cover text-layer trust, RTL guard, OSD parsing,
  TSV confidence/line boxes, Arabic normalization preservation, range parsing and JSON output.
- `crates/core/tests/ocr_pages.rs` checks page-by-page text-layer reuse and page windows when
  Ghostscript is available; it explicitly does not exercise Tesseract.
- No end-to-end accuracy benchmark exists yet; do not quote accuracy figures until one is
  run and its corpus is committed.
