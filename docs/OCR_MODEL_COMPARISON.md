# OCR Model Comparison

Status: **evaluation not completed**. No candidate model below has been downloaded, benchmarked
or integrated in this repository. Upstream accuracy numbers are cited as upstream claims, not
as results measured here; do not present them as verified for Zeidex Convert.

## Current baseline

- Engine: external Tesseract binary (`tesseract`), language data resolved by the bundled
  `tessdata` lookup in `crates/core/src/runner.rs` / `crates/core/src/tools.rs`.
- Text-layer PDF pages are reused when trustworthy (`crates/core/src/ocr.rs`).
- Structured output: page text/engine/language plus Tesseract TSV line boxes and confidence.
- Weaknesses: Tesseract-only coverage, no layout/table/reading-order reconstruction, no bundled
  model/runtime, no per-language model management, no benchmark suite.

## Candidate matrix (selection pending measurement)

| Candidate | Role considered | Upstream claim (not verified here) | Runtime / packaging concern |
|---|---|---|---|
| PaddleOCR-VL-1.8 | High-accuracy document/structure OCR | Official docs describe a 0.9B document model and multilingual support; upstream reports an Arabic MDPBench score of 94.20 | Needs native Paddle/Transformers inference path or a verified export; large model; CPU cost must be measured |
| PP-OCRv5 mobile rec (incl. Arabic) | Fast lightweight OCR / fallback | Official Arabic `arabic_PP-OCRv5_mobile_rec` is about 7.6 MB with an upstream 81.27% recognition metric | Needs verified runtime path; recognition accuracy is not end-to-end document accuracy |
| RapidOCR | ONNX-based OCR stack | ONNX deployment convenience; multilingual coverage must be verified per model | Verify Arabic support/config before adoption |
| Surya OCR | Multilingual OCR + layout/tables | Upstream claims multilingual layout/tables | Verify current license, model size, desktop packaging feasibility |
| Tesseract | Retained secondary fallback | Existing baseline | Already integrated; keep as fallback/coverage option |

Official references to verify before adoption:

- https://github.com/PaddlePaddle/PaddleOCR
- https://huggingface.co/PaddlePaddle/PaddleOCR-VL-1.8
- https://www.paddleocr.ai/latest/en/version3.x/pipeline_usage/PaddleOCR-VL.html
- https://github.com/PaddlePaddle/PaddleOCR/blob/main/docs/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.en.md
- https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec
- https://github.com/RapidAI/RapidOCR
- https://github.com/suryatmodulus/surya-ocr
- https://github.com/pykeio/ort
- https://tesseract-ocr.github.io/tessdoc/

## Decision rules

1. Choose a model only after measured Arabic, English and mixed-direction results on the
   project corpus (`docs/OCR_BENCHMARKS.md`), not from headline benchmarks.
2. Verify license and redistribution terms for both runtime and model weights before bundling.
3. Prefer the smallest architecture that meets accuracy and packaging requirements; do not
   ship duplicate Python/C++/Rust layers without a measured reason.
4. Never fabricate hashes, signatures, language support lists or benchmark results.
5. Tesseract remains available as a fallback until another engine demonstrably replaces it.
