"""Local OCR engines. PaddleOCR 3.x (PP-OCRv5 mobile det + language-specific rec) is the baseline engine;
Tesseract is used only if a `tesseract` binary is present (it is not installed on the dev machine).
Engines load lazily and stay resident (mobile models: small). Model files live in ml/doc/models."""

from __future__ import annotations

import os
import shutil
import threading
from pathlib import Path

import numpy as np

MODELS = Path(__file__).resolve().parents[1] / "models"
os.environ.setdefault("PADDLE_PDX_CACHE_HOME", str(MODELS))
os.environ.setdefault("PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK", "True")
_LOCK = threading.Lock()
_ENGINES: dict[str, object] = {}
REC_MODELS = {"en": "en_PP-OCRv5_mobile_rec", "hi": "devanagari_PP-OCRv5_mobile_rec"}
DET_MODEL = "PP-OCRv5_mobile_det"


def engine_info() -> dict:
    import paddle
    import paddleocr
    return {"engine": "paddleocr", "version": paddleocr.__version__, "paddle": paddle.__version__, "det_model": DET_MODEL,
            "rec_models": REC_MODELS, "tesseract_available": shutil.which("tesseract") is not None}


def _engine(lang: str):
    with _LOCK:
        if lang not in _ENGINES:
            from paddleocr import PaddleOCR
            _ENGINES[lang] = PaddleOCR(text_detection_model_name=DET_MODEL, text_recognition_model_name=REC_MODELS[lang],
                                       use_doc_orientation_classify=True, use_doc_unwarping=False, use_textline_orientation=False)
        return _ENGINES[lang]


def _run(lang: str, bgr: np.ndarray) -> list[dict]:
    res = _engine(lang).predict(bgr)
    lines = []
    for r in res:
        texts, scores, boxes = r["rec_texts"], r["rec_scores"], r["rec_boxes"]
        for t, s, b in zip(texts, scores, boxes):
            if t.strip():
                lines.append({"text": t, "confidence": round(float(s), 4), "bbox": [int(v) for v in b], "rec_model": REC_MODELS[lang]})
    return lines


def _iou(a, b) -> float:
    x1, y1, x2, y2 = max(a[0], b[0]), max(a[1], b[1]), min(a[2], b[2]), min(a[3], b[3])
    inter = max(0, x2 - x1) * max(0, y2 - y1)
    ua = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / ua if ua else 0.0


def recognise(bgr: np.ndarray, languages: tuple[str, ...] = ("en",)) -> list[dict]:
    """OCR lines in reading order. With several languages, each detected line keeps the recognition
    with the highest confidence (same detector, so boxes align)."""
    merged: list[dict] = []
    for lang in languages:
        for line in _run(lang, bgr):
            match = next((m for m in merged if _iou(m["bbox"], line["bbox"]) > 0.5), None)
            if match is None:
                merged.append(line)
            elif line["confidence"] > match["confidence"]:
                merged[merged.index(match)] = line
    merged.sort(key=lambda l: (round(l["bbox"][1] / 12), l["bbox"][0]))
    return merged


def has_devanagari(text: str) -> bool:
    return any("ऀ" <= ch <= "ॿ" for ch in text)
