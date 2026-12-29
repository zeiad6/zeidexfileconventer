# OCR Architecture

Status: **current implementation is Tesseract-only**. The multi-engine PaddleOCR-VL /
PP-OCRv5 / ONNX Runtime architecture described in the engineering brief is **not implemented
yet**; this document separates what ships today from the planned work so nothing is claimed
before it is tested.

## What ships today

Entry points:

- Core operation: `Op::Ocr` in `crates/core/src/ops.rs`.
- Planning: `Step::OcrDocument` in `crates/core/src/plan.rs` (rasterised PDF pages or an image).
- Execution: `crates/core/src/runner.rs` calls `crate::ocr::run_document`.
- Engine: external `tesseract` binary located through `Tool::Tesseract`
  (`crates/core/src/tools.rs`); PDF rasterisation/text probing uses `Tool::Ghostscript`;
  rotation uses `Tool::Ffmpeg`.

Per-page flow (`crates/core/src/ocr.rs`):

1. PDF pages are probed once with Ghostscript `txtwrite`; if probing fails, every page is
   rasterised with `pnggray` at the requested DPI.
2. Each page is decided independently:
   - `TextLayer::Auto` reuses an existing text layer only when it has enough real words
     (`has_text_layer`) and is not predominantly right-to-left (`rtl_share < 0.05`). The RTL
     guard exists because PDF stores shaped Arabic in visual order and extracting it returns
     reversed words; such pages are rasterised and recognised instead.
   - `TextLayer::Always` relaxes the direction rule, never the length rule.
   - `TextLayer::Never` always recognises.
3. Recognition runs Tesseract with `--psm 3` and requests `txt`, `tsv` and (for searchable
   PDF) `pdf` in one pass.
4. `Rotation::Auto` asks Tesseract OSD (`--psm 0`); if mean word confidence is below 55 it
   retries the other right angles and keeps the highest-confidence result.
5. Text is cleaned by `normalize`, which only collapses whitespace/control characters. Arabic
   letters, harakat, tatweel, Arabic-Indic digits and directional marks are left untouched.

Limits and resource guards:

- DPI is clamped to `72..=600` (`DEFAULT_DPI` is 300).
- Pages are recognised in parallel with at most 4 workers (`MAX_PARALLEL_PAGES`).
- Page windows (`--pages`) are validated; a start past the end fails instead of clamping.
- A failed page stays as an empty page slot so page numbering never shifts.

## Structured result (phase 0)

`crates/core/src/ocr.rs` now returns structured per-page data in addition to text:

- `Page`: `number`, `source` (`TextLayer` or `Ocr`), `rotation`, `confidence`, `text`,
  `lines`, `engine`, `lang`, `pdf`.
- `TextLine`: `order` (1-based reading order), `text`, `confidence`, and a source-image
  bounding box (`left`, `top`, `width`, `height`) parsed from Tesseract TSV word rows by
  `parse_tsv_lines`.
- Line boxes are in the coordinates of the image/page raster handed to Tesseract (for PDFs,
  that is the rendered image at the requested DPI, not PDF points). Text-layer pages have no
  OCR line boxes.
- `assemble_json` writes each line with its `bbox` and confidence, plus page `engine` and
  `lang`. This is a structured extraction format; it is not layout reconstruction or
  table/formula extraction.
- No model version string is stored yet because the only engine is the external Tesseract
  binary; a region-level confidence is a mean of Tesseract word confidences, not calibrated
  probability.

## Not implemented yet (planned)

The following are required by the wider OCR mandate but are absent from the codebase today:

- Bundled inference runtime (native `ort`/ONNX Runtime or a supervised bundled worker) and
  model manager with download/verify/atomic install/rollback.
- PaddleOCR-VL-1.8 and PP-OCRv5 providers, and any multi-engine selection/fallback policy.
- Region-level layout analysis (titles, tables, formulas), reading-order reconstruction for
  multi-column pages, and table reconstruction.
- Preprocessing beyond orientation: deskew, perspective, denoise, adaptive thresholding.
- Benchmark corpus with CER/WER/reading-order measurements by language and document type.
- Offline model-pack installation outside the app.
- Optional OCR review/edit UI and side-by-side page view.

See `docs/OCR_MODEL_COMPARISON.md`, `docs/OCR_MODEL_MANAGEMENT.md`,
`docs/OCR_BENCHMARKS.md`, and `docs/OCR_TROUBLESHOOTING.md` for the planning and current
operational limits.
