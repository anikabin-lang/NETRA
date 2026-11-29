"""Reproducible image preprocessing. The original bytes are never modified; every step is recorded."""

from __future__ import annotations

import io

import cv2
import numpy as np
from PIL import Image, ImageOps

from .limits import MAX_IMAGE_PIXELS, EvidenceError


def load_image(data: bytes) -> np.ndarray:
    Image.MAX_IMAGE_PIXELS = MAX_IMAGE_PIXELS
    try:
        img = Image.open(io.BytesIO(data))
        img = ImageOps.exif_transpose(img).convert("RGB")
    except Image.DecompressionBombError as e:
        raise EvidenceError("image_too_large", "image exceeds the pixel limit") from e
    except Exception as e:
        raise EvidenceError("corrupt_image", "image could not be decoded") from e
    return cv2.cvtColor(np.array(img), cv2.COLOR_RGB2BGR)


def deskew_angle(gray: np.ndarray) -> float:
    """Small-angle skew estimate from the minimum-area rectangle of dark (text) pixels."""
    thr = cv2.threshold(gray, 0, 255, cv2.THRESH_BINARY_INV + cv2.THRESH_OTSU)[1]
    pts = cv2.findNonZero(thr)
    if pts is None or len(pts) < 50:
        return 0.0
    angle = cv2.minAreaRect(pts)[-1]
    if angle > 45:
        angle -= 90
    return float(angle) if abs(angle) <= 15 else 0.0


def preprocess(bgr: np.ndarray) -> tuple[np.ndarray, list[dict]]:
    steps: list[dict] = []
    h, w = bgr.shape[:2]
    if max(h, w) < 1000:  # low resolution: upscale for OCR
        f = 1000 / max(h, w)
        bgr = cv2.resize(bgr, None, fx=f, fy=f, interpolation=cv2.INTER_CUBIC)
        steps.append({"step": "upscale", "factor": round(f, 3)})
    gray = cv2.cvtColor(bgr, cv2.COLOR_BGR2GRAY)
    angle = deskew_angle(gray)
    if abs(angle) >= 0.5:
        (hh, ww) = gray.shape
        M = cv2.getRotationMatrix2D((ww / 2, hh / 2), angle, 1.0)
        bgr = cv2.warpAffine(bgr, M, (ww, hh), flags=cv2.INTER_CUBIC, borderMode=cv2.BORDER_REPLICATE)
        steps.append({"step": "deskew", "degrees": round(angle, 2)})
    lab = cv2.cvtColor(bgr, cv2.COLOR_BGR2LAB)
    l, a, b = cv2.split(lab)
    l = cv2.createCLAHE(clipLimit=2.0, tileGridSize=(8, 8)).apply(l)
    bgr = cv2.cvtColor(cv2.merge((l, a, b)), cv2.COLOR_LAB2BGR)
    steps.append({"step": "clahe_contrast", "clip": 2.0})
    bgr = cv2.fastNlMeansDenoisingColored(bgr, None, 3, 3, 7, 21)
    steps.append({"step": "denoise", "h": 3})
    return bgr, steps
