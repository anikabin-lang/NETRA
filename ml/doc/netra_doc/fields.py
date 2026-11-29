"""Financial field CANDIDATES with provenance. Nothing here is a verified fact.

Every candidate: field, raw, normalized, page, bbox (None for native PDF text), source (native_text|ocr|qr),
engine, confidence, verification_status ("unverified" | "requires_human_confirmation"), checks.
Account numbers are always masked in `normalized` and always require human confirmation (NETRA-Vision
misread 5/60 account numbers; OCR can too). Format checks are NOT ownership or authenticity checks.
"""

from __future__ import annotations

import re

GSTIN = re.compile(r"\b(\d{2}[A-Z]{5}\d{4}[A-Z][1-9A-Z]Z[0-9A-Z])\b")
IFSC = re.compile(r"\b([A-Z]{4}0[A-Z0-9]{6})\b")
UPI = re.compile(r"\b([a-zA-Z0-9._-]{2,64}@[a-zA-Z][a-zA-Z0-9]{1,30})(?![a-zA-Z0-9.@-])")  # UPI handles have no dot
ACCOUNT = re.compile(r"(?i)(?:a/?c|account|acct|खाता)[^0-9\n]{0,25}?((?:\d[ -]?){9,18})")
INVOICE_NO = re.compile(r"(?i)(?:invoice|inv|bill|इनवॉइस|इनवाइस|इन्वॉइस|बीजक)\s*(?:no\.?|number|#|सं\.?|क्रमांक)?\s*[:\-]?\s*([A-Z0-9][A-Z0-9/\-]{2,30})")
PO_NO = re.compile(r"(?i)\b(?:p\.?o\.?|purchase order)\s*(?:no\.?|number|#)?\s*[:\-]?\s*([A-Z0-9][A-Z0-9/\-]{2,30})")
DATE = re.compile(r"(?<![\w/.-])(\d{1,2}[./-]\d{1,2}[./-](?:\d{4}|\d{2})(?![\w/.-])|\d{4}-\d{2}-\d{2}|\d{1,2}\s+(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+\d{4})\b", re.I)
AMOUNT = re.compile(r"(?:₹|rs\.?|inr)?\s*(\d{1,3}(?:,\d{2,3})+(?:\.\d{1,2})?|\d+\.\d{2})", re.I)
LABELS = {  # most specific first: "Sub-total" must not be read as "Total"
    "subtotal": re.compile(r"(?i)(?:\bsub[- ]?total\b|\btaxable value\b|उप\s*योग)"),
    "total": re.compile(r"(?i)(?:\bgrand total\b|\btotal amount\b|\bamount payable\b|\btotal\b|कुल\s*राशि)"),
    "tax": re.compile(r"(?i)(?:\b[ics]?gst\b|\btax\b|कर\s*\()"),
}
BENEFICIARY = re.compile(r"(?i)(?:beneficiary|account\s*name|a/c\s*name|payee|लाभार्थी)\s*(?:name)?\s*[:\-]\s*([^\n|]{3,80})")
BANK = re.compile(r"(?i)\b(?:bank\s*name|bank)\s*[:\-]\s*([^\n|,]{3,60})")
# No \b around Devanagari: vowel signs are combining marks, so Python's \b does not fire after them.
DUE = re.compile(r"(?i)(?:\bdue\s*date\b|\bpayment\s*due\b|देय\s*तिथि)")
_GST_CHARS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"


def gstin_checksum_ok(g: str) -> bool:
    total = 0
    for i, ch in enumerate(g[:14]):
        v = _GST_CHARS.index(ch) * (2 if i % 2 else 1)
        total += v // 36 + v % 36
    return _GST_CHARS[(36 - total % 36) % 36] == g[14]


def _valid_date(s: str) -> bool:
    parts = re.split(r"[./-]", s)
    if len(parts) != 3 or not all(p.isdigit() for p in parts):
        return True  # month-name or ISO forms are matched by their own pattern
    a, b, _ = (int(x) for x in parts)
    return (1 <= a <= 31 and 1 <= b <= 12) or (1 <= b <= 31 and 1 <= a <= 12)


def amount_value(raw: str) -> int | None:
    """Rupees to paise (integer minor units; never floats)."""
    s = raw.replace(",", "")
    if not re.fullmatch(r"\d+(\.\d{1,2})?", s):
        return None
    whole, _, frac = s.partition(".")
    return int(whole) * 100 + int((frac + "00")[:2])


def mask_account(digits: str) -> str:
    return "X" * max(0, len(digits) - 4) + digits[-4:]


def extract(lines: list[dict], page: int, source: str, engine: str | None) -> list[dict]:
    """lines: [{text, bbox?, confidence?}] for one page, in reading order."""
    out: list[dict] = []

    def add(field, raw, normalized, line, status="unverified", checks=None):
        out.append({"field": field, "raw": raw, "normalized": normalized, "page": page, "bbox": line.get("bbox"), "source": source,
                    "engine": engine, "confidence": line.get("confidence"), "verification_status": status, "checks": checks or {}})

    for idx, line in enumerate(lines):
        t = line["text"]
        for m in GSTIN.finditer(t):
            add("gstin", m.group(1), m.group(1), line, checks={"format": True, "checksum_valid": gstin_checksum_ok(m.group(1)),
                                                              "note": "format/checksum only; not proof of registration"})
        for m in IFSC.finditer(t):
            add("ifsc", m.group(1), m.group(1), line, checks={"format": True, "note": "format only; not proof the branch or account is genuine"})
        for m in UPI.finditer(t):
            add("upi_id", m.group(1), m.group(1).lower(), line, checks={"format": True, "note": "format only; existence and ownership unknown"})
        for m in ACCOUNT.finditer(t):
            digits = re.sub(r"\D", "", m.group(1))
            if 9 <= len(digits) <= 18:
                add("account_number", mask_account(digits), mask_account(digits), line, status="requires_human_confirmation",
                    checks={"digits": len(digits), "note": "masked; extracted account numbers are never trusted (D-033)"})
        for regex, field in ((INVOICE_NO, "invoice_number"), (PO_NO, "po_number")):
            m = regex.search(t)
            if m and any(ch.isdigit() for ch in m.group(1)):
                add(field, m.group(1), m.group(1).upper(), line)
        prev = lines[idx - 1]["text"] if idx > 0 else ""
        for m in DATE.finditer(t):
            if not _valid_date(m.group(1)):
                continue
            # the label may sit just before the date on the same line, or alone on the previous OCR line
            is_due = bool(DUE.search(t[: m.start()][-40:])) or (not DATE.search(prev) and bool(DUE.search(prev[-40:])))
            add("due_date" if is_due else "date", m.group(1), m.group(1), line)
        for regex, field in ((BENEFICIARY, "beneficiary_name"), (BANK, "bank_name")):
            m = regex.search(t)
            if m:
                add(field, m.group(1).strip(), m.group(1).strip(), line)
        for label, regex in LABELS.items():
            if regex.search(t):
                # amount on the same line, or on the next line (table layouts)
                for cand in (t, lines[idx + 1]["text"] if idx + 1 < len(lines) else ""):
                    am = list(AMOUNT.finditer(cand))
                    if am:
                        raw = am[-1].group(1)
                        add(label, raw, amount_value(raw), line, checks={"unit": "paise", "currency_guess": "INR"})
                        break
                break
    return out
