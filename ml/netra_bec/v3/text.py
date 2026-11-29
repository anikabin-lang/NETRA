"""Text normalisation shared by training and inference (NETRA-BEC 0.3).

The same function runs on MeAJOR (already anonymised with [TOKEN]s), on NETRA drafts and
generated records, and on live input in the inference worker (re-implemented in
worker/normalise.mjs; parity is tested). It masks identifiers the public corpus masks
(URLs, e-mail addresses, phone numbers, account-like numbers, IFSC, amounts) so the model
cannot key on them, strips zero-width characters and normalises width (NFKC).
"""

from __future__ import annotations

import re
import unicodedata

PREPROCESSING_VERSION = "netra-text-1"
ZERO_WIDTH = re.compile("[​‌‍⁠﻿]")
RULES = [
    (re.compile(r"(?i)\b(?:https?://|www\.)[^\s<>\"]+"), "[URL]"),
    (re.compile(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+"), "[EMAIL_ADDRESS]"),
    (re.compile(r"\b[A-Z]{4}0[A-Z0-9]{6}\b"), "[FINANCIAL_INFO]"),  # IFSC
    (re.compile(r"(?i)(?:rs\.?|inr|₹)\s?\d[\d,]*(?:\.\d+)?(?:\s?(?:lakh|lac|crore|k))?"), "[FINANCIAL_INFO]"),
    (re.compile(r"\+?\d[\d -]{8,}\d"), "[PHONE_NUMBER]"),  # also long account-like digit runs
]


def normalise(text: str | None) -> str:
    t = unicodedata.normalize("NFKC", text or "")
    t = ZERO_WIDTH.sub("", t)
    for rx, tok in RULES:
        t = rx.sub(tok, t)
    t = re.sub(r"[ \t]+", " ", t)
    return re.sub(r"\n{3,}", "\n\n", t).strip()


def mask_address(addr: str | None) -> str:
    """Keep the domain (a text-visible cue) but never the local part."""
    if not addr or "@" not in addr:
        return ""
    return "[USERNAME]@" + addr.rsplit("@", 1)[1].lower()


def phishing_view(subject: str | None, body: str | None) -> str:
    """Task A input: subject + body only (MeAJOR headers leak the source and label)."""
    return normalise(f"{subject or ''}\n\n{body or ''}")


def message_view(from_name: str | None, from_address: str | None, reply_to: str | None, subject: str | None, body: str | None) -> str:
    """Tasks B/C input: visible header cues + subject + body."""
    head = f"From: {normalise(from_name or '')} <{mask_address(from_address)}>"
    if reply_to:
        head += f" | Reply-To: <{mask_address(reply_to)}>"
    return head + "\n" + phishing_view(subject, body)
