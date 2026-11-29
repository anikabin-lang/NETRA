"""Shared model, tokenisation, inference and metric helpers."""

from __future__ import annotations

import json
import os
import random
from pathlib import Path

import numpy as np
import torch
from sklearn.metrics import accuracy_score, classification_report, confusion_matrix, f1_score

from .labels import ID2LABEL, LABEL2ID, LABELS


def set_seed(seed: int) -> None:
    random.seed(seed)
    np.random.seed(seed)
    torch.manual_seed(seed)
    os.environ["PYTHONHASHSEED"] = str(seed)


def pick_device(preference: str = "auto") -> torch.device:
    if preference != "auto":
        return torch.device(preference)
    if torch.backends.mps.is_available():
        return torch.device("mps")
    return torch.device("cpu")


def load_config(path: Path) -> dict:
    return json.loads(path.read_text())


def batches(items: list, size: int):
    for i in range(0, len(items), size):
        yield items[i : i + size]


@torch.no_grad()
def predict_proba(model, tokenizer, texts: list[str], device: torch.device, max_length: int, batch_size: int = 16) -> np.ndarray:
    model.eval()
    out = []
    for chunk in batches(texts, batch_size):
        enc = tokenizer(chunk, truncation=True, max_length=max_length, padding=True, return_tensors="pt").to(device)
        logits = model(**enc).logits.float()
        out.append(torch.softmax(logits, dim=-1).cpu().numpy())
    return np.concatenate(out) if out else np.zeros((0, len(LABELS)))


def metrics(y_true: list[int], y_pred: list[int]) -> dict:
    labels = list(range(len(LABELS)))
    report = classification_report(
        y_true, y_pred, labels=labels, target_names=list(LABELS), output_dict=True, zero_division=0
    )
    return {
        "n": len(y_true),
        "accuracy": round(float(accuracy_score(y_true, y_pred)), 4),
        "macro_f1": round(float(f1_score(y_true, y_pred, labels=labels, average="macro", zero_division=0)), 4),
        "per_class": {
            name: {k: round(float(report[name][k]), 4) for k in ("precision", "recall", "f1-score", "support")}
            for name in LABELS
        },
        "confusion_matrix": {"labels": list(LABELS), "rows_true_cols_pred": confusion_matrix(y_true, y_pred, labels=labels).tolist()},
    }


def label_ids(records: list[dict]) -> list[int]:
    return [LABEL2ID[r["label"]] for r in records]


__all__ = ["ID2LABEL", "LABEL2ID", "LABELS", "set_seed", "pick_device", "load_config", "predict_proba", "metrics", "label_ids"]
