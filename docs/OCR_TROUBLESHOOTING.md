# OCR Troubleshooting

This page documents the current Tesseract-based OCR path in `crates/core/src/ocr.rs`.

## "Tesseract OCR not found"

The core locates the binary through `ZEIDEX_TESSERACT`, bundled engine directories, `PATH`
and platform install directories (`crates/core/src/tools.rs`). Install Tesseract or set
`ZEIDEX_TESSERACT` to the executable path. The app does not download an OCR engine or language
data automatically.

## Missing language data

Recognition passes `-l <lang>` to Tesseract. If a language cannot be loaded, Tesseract exits
non-zero and the page fails with its stderr diagnostic. Install the matching Tesseract
language pack or point the bundled `tessdata` directory at one that contains it. The error
is reported per page; other pages can still succeed.

## Arabic text looks reversed or missing

- For born-digital PDFs with Arabic, `TextLayer::Auto` refuses to reuse the embedded text layer
  because PDF stores shaped Arabic in visual order; the page is rasterised and recognised.
  If you force `text-layer=always`, you may get reversed visual-order text.
- `normalize` does not reverse strings, strip harakat, or normalize Arabic letters/digits. If
  output is wrong, inspect the source scan and the chosen language/model instead of applying
  post-hoc text reversal.
- Ensure the Tesseract Arabic language pack (`ara`) is installed and pass e.g.
  `--lang ara+eng` for mixed documents.

## Rotation or low confidence

`Rotation::Auto` uses Tesseract OSD (`--psm 0`). Sparse pages may skip OSD; if mean word
confidence is under 55 the engine retries 90/180/270 degrees and keeps the best result. A fixed
rotation can be requested with `--rotate 90|180|270` when automatic detection is unreliable.
This is limited orientation handling; deskew and perspective correction are not implemented.

## Output differences

- `txt`: pages separated by form feed (`\u{0c}`).
- `md`: one `## Page N` heading per page.
- `json`: pages include `source`, `engine`, `lang`, `rotation`, `confidence`, `text`, and
  `lines` with `order`, `text`, `confidence`, `bbox` (`x`,`y`,`w`,`h` in rendered-image pixels)
  plus a `failed` list. For PDFs, coordinates are on the page image rendered at the requested
  DPI, not PDF points. Text-layer pages have an empty `lines` array.
- `pdf`: searchable PDF built from per-page Tesseract PDF outputs and merged with Ghostscript;
  pages read from a text layer are copied with Ghostscript `pdfwrite`.

## Pages fail but the job continues

A failed page becomes an empty page slot in the output so page numbering stays stable and the
error is recorded in the report/JSON. If every page fails, the job fails with the first page
error instead of writing an empty document.

## Known limits

No OCR model downloader, PaddleOCR-VL/PP-OCRv5 runtime, layout/table reconstruction, deskew
preprocessing, benchmark corpus or OCR review UI exists yet. See
`docs/OCR_ARCHITECTURE.md` for the current scope.
