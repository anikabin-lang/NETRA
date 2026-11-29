# NETRA document intelligence worker (`ml/doc`, D-043)

Local, private worker that turns evidence files into extracted text and **unverified** financial field candidates.
It uses no hosted OCR (no Mistral or any other API) and no network access while processing.

| Stage | Implementation |
|---|---|
| Type detection | File signatures (`%PDF-`, PNG, JPEG, WEBP, EML headers). Extensions and declared MIME types are not trusted |
| PDF | pypdf 7.2.0 native text first. Pages with fewer than 40 characters, or with Devanagari native text (measured: broken conjunct order), are rendered with pypdfium2 5.15.2 at 200 dpi and OCR-ed. Encrypted PDFs and PDFs over 20 pages are rejected |
| Images | Pillow EXIF transpose, upscaling under 1000 px, deskew (±15°), CLAHE contrast, light denoise (OpenCV 5.1.0). The original bytes are never modified; every step is recorded |
| OCR | PaddleOCR 3.7.0 on paddlepaddle 3.3.1 (CPU): `PP-OCRv5_mobile_det`, `en_PP-OCRv5_mobile_rec`, `devanagari_PP-OCRv5_mobile_rec`, plus the doc-orientation classifier (handles 90° rotation). Per detected line, the higher-confidence recognition wins |
| QR | OpenCV ArUco-based QR detector. Payloads classified as `upi_payment_uri` / `url` / `text`; **never opened** |
| Fields | Rule-based candidates with page, bbox, source, engine, confidence: GSTIN (with checksum), IFSC, UPI ID, account number (**masked; always `requires_human_confirmation`**), invoice/PO number, dates, due date, total/subtotal/tax (integer paise), beneficiary, bank |
| Tables | Rows of cells kept in reading order (never flattened) |
| EML | Python `email` (stdlib). Headers, plain or HTML body (scripts dropped), attachments processed by the same pipeline; their fields are labelled `attachment:<name>:<source>` |
| Statuses | `processed`, `partially_processed`, `unsupported`, `failed`, `requires_review` |

Tesseract is **not installed** on the development machine, and installing it would be a system-wide Homebrew
change, so it was not done. The code reports `tesseract_available` in `/healthz`. To add it later, with the
owner's permission: `brew install tesseract tesseract-lang` (eng + hin).

## Install and run

```sh
cd ml/doc
uv venv .venv --python /opt/homebrew/bin/python3.12 && uv pip install --python .venv/bin/python -r requirements.txt
NETRA_DOC_WORKER_TOKEN=$(openssl rand -hex 24) PYTHONPATH=. .venv/bin/python -m netra_doc.server     # 127.0.0.1:8789
PYTHONPATH=. .venv/bin/python -m unittest discover -s tests -t .                                     # 14 tests
PYTHONPATH=. .venv/bin/python fixtures/build_html.py --out fixtures/generated                         # synthetic fixtures
NETRA_PUPPETEER_CORE=<puppeteer-core> node fixtures/render.mjs fixtures/generated                    # Chrome render
PYTHONPATH=. .venv/bin/python fixtures/evaluate_ocr.py --dir fixtures/generated --out ../reports/doc-v1/ocr_eval.json
```

OCR models download on first use into `ml/doc/models/` (git-ignored, about 30 MB). The environment is about 880 MB.
The backend enables the worker with `NETRA_DOC_WORKER_ENABLED=true`, `NETRA_DOC_WORKER_URL`,
`NETRA_DOC_WORKER_TOKEN`.

## Measured (synthetic Chrome-rendered fixtures: 3 invoices in en / hi / mixed; a development set, not a benchmark)

`ml/reports/doc-v1/ocr_eval.json`:

| Variant | Mean CER | Mean WER | Field exact match | QR decoded | Seconds |
|---|---|---|---|---|---|
| Digital PDF (native text; OCR for the Devanagari page) | 0.016 | 0.054 | 1.00 | 2/3 | 9.5 |
| Screenshot PNG | 0.025 | 0.071 | 1.00 | 3/3 | 11.3 |
| Scanned PDF (image only) | 0.038 | 0.080 | 0.95 | 3/3 | 12.5 |
| Rotated 90° | 0.047 | 0.086 | 0.95 | 3/3 | 10.5 |
| Skewed 4° | 0.040 | 0.079 | 1.00 | 3/3 | 10.2 |
| Low resolution (45%) | 0.046 | 0.083 | 1.00 | 1/3 | 7.9 |
| Noisy JPEG q40 | 0.033 | 0.115 | 0.95 | 3/3 | 10.4 |
| WEBP | 0.028 | 0.076 | 0.95 | 3/3 | 10.5 |

- Peak RSS: 2.7 GB.
- Account numbers were never unmasked.
- The field rules were adjusted after seeing these fixtures (Devanagari `\b`, an invoice spelling variant, date
  validation, label order), so these numbers are optimistic. Real scans and photos are untested.

**PaddleOCR-VL-1.6** (Apache-2.0, rev `132c45f52c0a`, 1.92 GB) runs on the M2 through MLX-VLM 0.8.1 (vision
venv): about 7.5 s per page, peak 2.5 GB MLX memory (`doc/vlm_benchmark.py`, `reports/doc-v1/paddleocr_vl.json`).
On 2 images:

| Image | PaddleOCR-VL CER | PaddleOCR mobile CER |
|---|---|---|
| English | 0.000 | 0.020 |
| Hindi | 0.057, and part of the content was omitted | 0.035 |

Evaluated as an on-demand challenger; **not integrated** (two images can't justify the switch).
