"""QR detection and payload classification. Payloads are NEVER opened, fetched or trusted."""

from __future__ import annotations

from urllib.parse import parse_qs, urlparse

import cv2
import numpy as np


def classify(payload: str) -> dict:
    p = payload.strip()
    low = p.lower()
    if low.startswith("upi://"):
        q = {k: v[0] for k, v in parse_qs(urlparse(p).query).items()}
        return {"kind": "upi_payment_uri", "upi_id": q.get("pa"), "payee_name": q.get("pn"), "amount": q.get("am"),
                "currency": q.get("cu"), "note": "parsed format only; the UPI ID is not verified to exist or belong to the supplier"}
    if low.startswith(("http://", "https://")):
        u = urlparse(p)
        return {"kind": "url", "scheme": u.scheme, "host": (u.hostname or "").lower(), "note": "not opened; pass to URL analysis"}
    return {"kind": "text" if p else "unknown"}


def decode(bgr: np.ndarray) -> list[dict]:
    """OpenCV 5: the ArUco-based detector decodes multiple codes reliably; the classic detector's
    multi-decode returned nothing on clean synthetic codes, so it is only a single-code fallback."""
    out = []
    ok, texts, points, _ = cv2.QRCodeDetectorAruco().detectAndDecodeMulti(bgr)
    if not (ok and texts):
        t, pts, _ = cv2.QRCodeDetector().detectAndDecode(bgr)
        texts, points = ((t,), (pts[0],)) if t and pts is not None else ((), ())
    for t, pts in zip(texts, points):
        if t:
            x, y = pts[:, 0], pts[:, 1]
            out.append({"payload": t, "bbox": [int(x.min()), int(y.min()), int(x.max()), int(y.max())], **classify(t)})
    return out
