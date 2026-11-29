"""NETRA document/evidence pipeline: EML, PDF (native text first, OCR only for scanned pages), images,
QR codes, URLs, table rows and financial field candidates, with provenance on everything.

Statuses: processed | partially_processed | unsupported | failed | requires_review.
No step ever fabricates success: a failed engine yields an error entry and a degraded status.
"""

from __future__ import annotations

import email
import email.policy
import hashlib
import io
import re
import time
from html.parser import HTMLParser

import numpy as np

from . import fields, images, ocr, qr
from .limits import (DEADLINE_SECONDS, MAX_BYTES, MAX_PDF_PAGES, NATIVE_TEXT_MIN_CHARS, RENDER_DPI, EvidenceError, sniff)

SCHEMA_VERSION = "netra.doc.v1"
URL_RE = re.compile(r"(?i)\b(?:https?://|www\.)[^\s<>\"')]+")


class _Text(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts: list[str] = []
        self._skip = 0

    def handle_starttag(self, tag, attrs):
        if tag in ("script", "style"):
            self._skip += 1
        elif tag in ("br", "p", "div", "tr", "li"):
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag in ("script", "style") and self._skip:
            self._skip -= 1

    def handle_data(self, data):
        if not self._skip:
            self.parts.append(data)


def html_to_text(html: str) -> str:
    p = _Text()
    p.feed(html)
    return re.sub(r"\n{3,}", "\n\n", "".join(p.parts)).strip()


def table_rows(lines: list[dict], native: bool) -> list[dict]:
    """Rows of cells in reading order (not flattened). Native text: cells split on 2+ spaces. OCR: boxes
    grouped by vertical centre. Returns runs of >= 2 consecutive rows with >= 3 cells as tables."""
    rows: list[dict] = []
    if native:
        for i, l in enumerate(lines):
            cells = [c.strip() for c in re.split(r"\s{2,}", l["text"].strip()) if c.strip()]
            rows.append({"line_index": i, "cells": cells, "bbox": None})
    else:
        groups: list[list[dict]] = []
        for l in sorted(lines, key=lambda x: (x["bbox"][1] + x["bbox"][3]) / 2):
            cy = (l["bbox"][1] + l["bbox"][3]) / 2
            h = max(8, l["bbox"][3] - l["bbox"][1])
            if groups and abs(cy - groups[-1][0]["_cy"]) < h * 0.6:
                groups[-1].append({**l, "_cy": cy})
            else:
                groups.append([{**l, "_cy": cy}])
        for g in groups:
            g.sort(key=lambda x: x["bbox"][0])
            rows.append({"cells": [x["text"] for x in g], "bbox": [min(x["bbox"][0] for x in g), min(x["bbox"][1] for x in g),
                                                                   max(x["bbox"][2] for x in g), max(x["bbox"][3] for x in g)]})
    tables, cur = [], []
    for r in rows:
        if len(r["cells"]) >= 3:
            cur.append(r)
        else:
            if len(cur) >= 2:
                tables.append({"rows": cur})
            cur = []
    if len(cur) >= 2:
        tables.append({"rows": cur})
    return tables


class Ctx:
    def __init__(self, languages):
        self.languages = languages
        self.t0 = time.monotonic()
        self.errors: list[dict] = []
        self.engines_used: set[str] = set()

    def check_deadline(self):
        if time.monotonic() - self.t0 > DEADLINE_SECONDS:
            raise EvidenceError("timeout", f"processing exceeded {DEADLINE_SECONDS} s")


def _ocr_page(bgr: np.ndarray, ctx: Ctx, page: int) -> dict:
    pre, steps = images.preprocess(bgr)
    langs = ctx.languages
    lines = ocr.recognise(pre, langs)
    if "hi" not in langs and any(ocr.has_devanagari(l["text"]) for l in lines):
        lines = ocr.recognise(pre, langs + ("hi",))
    ctx.engines_used.add("paddleocr")
    codes = qr.decode(bgr) or qr.decode(pre)
    conf = [l["confidence"] for l in lines]
    return {"page": page, "source": "ocr", "preprocessing": steps, "lines": lines, "qr_codes": codes,
            "mean_confidence": round(float(np.mean(conf)), 4) if conf else None,
            "text": "\n".join(l["text"] for l in lines)}


def process_image(data: bytes, ctx: Ctx) -> list[dict]:
    return [_ocr_page(images.load_image(data), ctx, 1)]


def process_pdf(data: bytes, ctx: Ctx) -> list[dict]:
    import pypdf
    import pypdfium2 as pdfium
    try:
        reader = pypdf.PdfReader(io.BytesIO(data))
        if reader.is_encrypted:
            raise EvidenceError("encrypted_pdf", "encrypted PDFs are not supported")
        n = len(reader.pages)
    except EvidenceError:
        raise
    except Exception as e:
        raise EvidenceError("corrupt_pdf", "PDF could not be parsed") from e
    if n == 0:
        raise EvidenceError("empty_document", "PDF has no pages")
    if n > MAX_PDF_PAGES:
        raise EvidenceError("too_many_pages", f"PDF has more than {MAX_PDF_PAGES} pages")
    pages, doc = [], None
    for i in range(n):
        ctx.check_deadline()
        try:
            native = reader.pages[i].extract_text(extraction_mode="layout") or ""
        except Exception:
            native = ""
            ctx.errors.append({"page": i + 1, "stage": "native_text", "code": "extract_failed"})
        letters = [ch for ch in native if ch.isalpha()]
        devanagari_share = sum("\u0900" <= ch <= "\u097f" for ch in letters) / max(1, len(letters))
        if len(native.strip()) >= NATIVE_TEXT_MIN_CHARS and devanagari_share > 0.05:
            # Measured: embedded Devanagari text from PDFs often has broken conjunct order (CER 0.10 vs 0.035 for
            # OCR on the same page), so OCR the page and keep the reason.
            ctx.errors.append({"page": i + 1, "stage": "native_text", "code": "complex_script_native_text_replaced_by_ocr"})
            native = ""
        if len(native.strip()) >= NATIVE_TEXT_MIN_CHARS:
            lines = [{"text": l.rstrip()} for l in native.splitlines() if l.strip()]
            pages.append({"page": i + 1, "source": "native_text", "lines": lines, "text": "\n".join(l["text"] for l in lines),
                          "qr_codes": [], "mean_confidence": None})
            continue
        try:  # scanned page: render only this page
            doc = doc or pdfium.PdfDocument(data)
            pil = doc[i].render(scale=RENDER_DPI / 72).to_pil().convert("RGB")
            bgr = np.array(pil)[:, :, ::-1].copy()
            pages.append(_ocr_page(bgr, ctx, i + 1))
        except EvidenceError:
            raise
        except Exception:
            ctx.errors.append({"page": i + 1, "stage": "ocr", "code": "ocr_failed"})
            pages.append({"page": i + 1, "source": "failed", "lines": [], "text": "", "qr_codes": [], "mean_confidence": None})
    if doc is not None:
        doc.close()
    return pages


def process_eml(data: bytes, ctx: Ctx) -> tuple[dict, list[dict], list[dict]]:
    msg = email.message_from_bytes(data, policy=email.policy.default)
    body = msg.get_body(preferencelist=("plain", "html"))
    text = ""
    if body is not None:
        text = body.get_content()
        if body.get_content_type() == "text/html":
            text = html_to_text(text)
    header = {"from": str(msg.get("from", "")), "reply_to": str(msg.get("reply-to", "")) or None,
              "subject": str(msg.get("subject", "")), "date": str(msg.get("date", "")) or None,
              "body": text}
    attachments, children = [], []
    for part in msg.iter_attachments():
        payload = part.get_content() if isinstance(part.get_content(), bytes) else None
        name = part.get_filename() or "attachment"
        info = {"filename": name, "declared_type": part.get_content_type(), "bytes": len(payload or b""),
                "sha256": hashlib.sha256(payload).hexdigest() if payload else None}
        if payload:
            try:
                child = process(payload, name, ctx.languages, _ctx=ctx)
                info["status"] = child["status"]
                children.append(child)
            except EvidenceError as e:
                info["status"] = "unsupported" if e.code == "unsupported_type" else "failed"
                info["error"] = e.code
        attachments.append(info)
    return header, attachments, children


def process(data: bytes, filename: str | None = None, languages: tuple[str, ...] = ("en",), _ctx: Ctx | None = None) -> dict:
    if not data:
        raise EvidenceError("empty_document", "empty file")
    if len(data) > MAX_BYTES:
        raise EvidenceError("too_large", f"file exceeds {MAX_BYTES} bytes")
    kind = sniff(data, filename)
    ctx = _ctx or Ctx(languages)
    t0 = time.monotonic()
    result: dict = {"schema_version": SCHEMA_VERSION, "sha256": hashlib.sha256(data).hexdigest(), "bytes": len(data),
                    "detected_type": kind, "filename": filename}
    pages: list[dict] = []
    if kind == "pdf":
        pages = process_pdf(data, ctx)
    elif kind in ("png", "jpeg", "webp"):
        pages = process_image(data, ctx)
    elif kind == "eml":
        header, atts, children = process_eml(data, ctx)
        result.update(email=header, attachments=atts, attachment_results=children)
        pages = [{"page": 1, "source": "email_body", "lines": [{"text": l} for l in header["body"].splitlines() if l.strip()],
                  "text": header["body"], "qr_codes": [], "mean_confidence": None}]
    elif kind == "text":
        t = data.decode("utf-8", "replace")
        pages = [{"page": 1, "source": "text", "lines": [{"text": l} for l in t.splitlines() if l.strip()], "text": t, "qr_codes": [],
                  "mean_confidence": None}]
    cands, tables = [], []
    for p in pages:
        cands += fields.extract(p["lines"], p["page"], p["source"], "paddleocr" if p["source"] == "ocr" else None)
        for t in table_rows(p["lines"], native=p["source"] != "ocr") if p["lines"] else []:
            tables.append({"page": p["page"], **t})
        for code in p["qr_codes"]:
            if code["kind"] == "upi_payment_uri" and code.get("upi_id"):
                cands.append({"field": "upi_id", "raw": code["upi_id"], "normalized": code["upi_id"].lower(), "page": p["page"],
                              "bbox": code["bbox"], "source": "qr", "engine": "opencv_qr", "confidence": None,
                              "verification_status": "unverified", "checks": {"from_qr": True}})
    for child in result.get("attachment_results", []):  # surface attachment fields, labelled with their origin
        for c in child["field_candidates"]:
            cands.append({**c, "source": f"attachment:{child.get('filename') or 'file'}:{c['source']}"})
    full_text = "\n\n".join(p["text"] for p in pages)
    urls = sorted({u.rstrip(".,;") for u in URL_RE.findall(full_text)} |
                  {c["payload"] for p in pages for c in p["qr_codes"] if c["kind"] == "url"})
    failed_pages = sum(p["source"] == "failed" for p in pages)
    low_conf = [p["page"] for p in pages if p["mean_confidence"] is not None and p["mean_confidence"] < 0.80]
    if pages and failed_pages == len(pages):
        status = "failed"
    elif failed_pages or any(not e["code"].startswith("complex_script") for e in ctx.errors):
        status = "partially_processed"
    elif low_conf or any(c["verification_status"] == "requires_human_confirmation" for c in cands):
        status = "requires_review"
    else:
        status = "processed"
    result.update(status=status, pages=pages, text=full_text, field_candidates=cands, tables=tables,
                  urls=[{"url": u, "fetched": False} for u in urls], errors=ctx.errors, low_confidence_pages=low_conf,
                  ocr_engine=ocr.engine_info() if "paddleocr" in ctx.engines_used else None,
                  processing_ms=round((time.monotonic() - t0) * 1000))
    return result
