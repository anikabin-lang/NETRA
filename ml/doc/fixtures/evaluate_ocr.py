"""OCR/document pipeline evaluation on SYNTHETIC rendered fixtures (Chrome-rendered invoices).
Reference transcripts = the rendered page text, so CER/WER are measured, not assumed. Results describe
these clean synthetic renders and their degraded variants only, not real-world scans.

  PYTHONPATH=. .venv/bin/python fixtures/evaluate_ocr.py --dir fixtures/generated --out ../reports/doc-v1/ocr_eval.json
"""

from __future__ import annotations

import argparse
import io
import json
import re
import resource
import time
import unicodedata
from email.message import EmailMessage
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

from netra_doc.pipeline import process


def norm(t: str) -> str:
    return re.sub(r"\s+", " ", unicodedata.normalize("NFC", t)).strip()


def lev(a, b) -> int:
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]


def cer_wer(ref: str, hyp: str) -> dict:
    r, h = norm(ref), norm(hyp)
    rw, hw = r.split(), h.split()
    return {"cer": round(lev(r, h) / max(1, len(r)), 4), "wer": round(lev(rw, hw) / max(1, len(rw)), 4),
            "bag_of_words_recall": round(sum(min(rw.count(w), hw.count(w)) for w in set(rw)) / max(1, len(rw)), 4)}


def variants(png: Path) -> dict[str, tuple[bytes, str]]:
    img = cv2.imread(str(png))
    enc = lambda im, ext, *p: cv2.imencode(ext, im, list(p))[1].tobytes()  # noqa: E731
    h, w = img.shape[:2]
    M = cv2.getRotationMatrix2D((w / 2, h / 2), 4, 1.0)
    skew = cv2.warpAffine(img, M, (w, h), borderValue=(255, 255, 255))
    low = cv2.resize(img, None, fx=0.45, fy=0.45, interpolation=cv2.INTER_AREA)
    noisy = np.clip(img.astype(np.int16) + np.random.default_rng(0).normal(0, 12, img.shape).astype(np.int16), 0, 255).astype(np.uint8)
    pil = Image.open(png).convert("RGB")
    buf = io.BytesIO()
    pil.save(buf, "PDF", resolution=150)
    return {"screenshot_png": (png.read_bytes(), "x.png"), "scanned_pdf": (buf.getvalue(), "scan.pdf"),
            "rotated_90": (enc(cv2.rotate(img, cv2.ROTATE_90_CLOCKWISE), ".png"), "r.png"), "skewed_4deg": (enc(skew, ".png"), "s.png"),
            "low_resolution_45pct": (enc(low, ".png"), "l.png"), "noisy_jpeg_q40": (enc(noisy, ".jpg", cv2.IMWRITE_JPEG_QUALITY, 40), "n.jpg"),
            "webp": (enc(img, ".webp", cv2.IMWRITE_WEBP_QUALITY, 80), "w.webp")}


def field_hits(res: dict, truth: dict) -> dict:
    c = res["field_candidates"]
    vals = lambda f: {str(x["normalized"]) for x in c if x["field"] == f}  # noqa: E731
    acct = vals("account_number")
    return {"invoice_number": truth["invoice_number"] in vals("invoice_number"), "gstin": truth["gstin"] in vals("gstin"),
            "ifsc": truth["ifsc"] in vals("ifsc"), "upi_id": truth["upi_id"] in vals("upi_id"),
            "total": str(truth["total_paise"]) in vals("total"), "due_date": truth["due_date"] in vals("due_date"),
            "account_masked_last4": any(a.endswith(truth["account_last4"]) and set(a[:-4]) <= {"X"} for a in acct),
            "account_never_unmasked": not any(len(re.sub(r"\D", "", a)) > 4 for a in acct)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dir", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    truth = json.loads((a.dir / "truth.json").read_text())["docs"]
    rows = []
    for name, t in truth.items():
        ref = (a.dir / f"{name}.txt").read_text()
        langs = ("en",) if t["lang"] == "en" else ("en", "hi")
        cases = {"digital_pdf": ((a.dir / f"{name}.pdf").read_bytes(), "d.pdf"), **variants(a.dir / f"{name}.png")}
        for kind, (data, fname) in cases.items():
            t0 = time.monotonic()
            try:
                res = process(data, fname, langs)
                err = None
            except Exception as e:  # recorded, never hidden
                res, err = None, f"{type(e).__name__}: {getattr(e, 'code', '')}"
            row = {"doc": name, "lang": t["lang"], "variant": kind, "seconds": round(time.monotonic() - t0, 2), "error": err}
            if res:
                row.update(status=res["status"], sources=sorted({p["source"] for p in res["pages"]}), qr_found=sum(len(p["qr_codes"]) for p in res["pages"]),
                           **cer_wer(ref, res["text"]), fields=field_hits(res, t),
                           mean_ocr_confidence=next((p["mean_confidence"] for p in res["pages"] if p["mean_confidence"] is not None), None))
            rows.append(row)
            print(json.dumps({k: row.get(k) for k in ("doc", "variant", "status", "cer", "wer", "qr_found", "seconds", "error")}), flush=True)
    # multi-page PDF and EML with a PDF attachment
    mp = process((a.dir / "invoice_en_3pages.pdf").read_bytes(), "m.pdf", ("en",))
    m = EmailMessage()
    m["From"] = "Nilachal Accounts <accounts@nilachal-india.example>"
    m["Subject"] = "Invoice attached"
    m.set_content("Please find the invoice attached and pay today.")
    m.add_attachment((a.dir / "invoice_en.pdf").read_bytes(), maintype="application", subtype="pdf", filename="invoice.pdf")
    em = process(bytes(m), "mail.eml", ("en",))
    extra = {"multipage_pdf": {"pages": len(mp["pages"]), "sources": [p["source"] for p in mp["pages"]], "status": mp["status"]},
             "eml_with_pdf_attachment": {"attachments": [x.get("status") for x in em["attachments"]],
                                         "attachment_fields": sorted({c["field"] for r in em["attachment_results"] for c in r["field_candidates"]})}}
    print(json.dumps(extra))
    summary = {}
    for kind in sorted({r["variant"] for r in rows}):
        rs = [r for r in rows if r["variant"] == kind and r.get("cer") is not None]
        if rs:
            summary[kind] = {"n": len(rs), "mean_cer": round(float(np.mean([r["cer"] for r in rs])), 4), "mean_wer": round(float(np.mean([r["wer"] for r in rs])), 4),
                             "field_exact_match": round(float(np.mean([v for r in rs for k, v in r["fields"].items() if k != "account_never_unmasked"])), 4),
                             "qr_decoded": sum(r["qr_found"] > 0 for r in rs), "mean_seconds": round(float(np.mean([r["seconds"] for r in rs])), 2)}
    out = {"note": "SYNTHETIC rendered fixtures (3 invoices: en, hi, mixed). Not real-world scans.", "rows": rows, "by_variant": summary, **extra,
           "account_numbers_never_unmasked": all(r.get("fields", {}).get("account_never_unmasked", True) for r in rows),
           "peak_rss_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 2 ** 20)}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({"by_variant": summary, "peak_rss_mb": out["peak_rss_mb"], "accounts_masked": out["account_numbers_never_unmasked"]}, indent=1))


if __name__ == "__main__":
    main()
