"""Evaluation metrics for NETRA text models (taxonomy v2). numpy + scikit-learn only.

Rules encoded here (see ml/EXPERIMENT_PLAN.md):
- thresholds are chosen ONLY on validation (`choose_threshold`) and then frozen;
- confidence intervals use a GROUP bootstrap (resampling lineages/templates, not rows,
  because rows inside a group are correlated) and are reported only when the sample
  is large enough (`MIN_N`, `MIN_GROUPS`); otherwise "insufficient";
- every slice reports its n, so tiny slices are not over-read.
"""

from __future__ import annotations

from collections import defaultdict

import numpy as np
from sklearn.metrics import average_precision_score, confusion_matrix, f1_score, precision_recall_fscore_support

MIN_N = 30
MIN_GROUPS = 10


def _r(x):
    return None if x is None else round(float(x), 4)


def ece(conf: np.ndarray, correct: np.ndarray, bins: int = 15) -> float:
    """Expected calibration error (equal-width bins over confidence)."""
    conf, correct = np.asarray(conf, float), np.asarray(correct, float)
    edges = np.linspace(0, 1, bins + 1)
    total = 0.0
    for lo, hi in zip(edges[:-1], edges[1:]):
        m = (conf > lo) & (conf <= hi) if lo > 0 else (conf >= lo) & (conf <= hi)
        if m.any():
            total += m.mean() * abs(conf[m].mean() - correct[m].mean())
    return float(total)


def brier_multiclass(y_idx: np.ndarray, proba: np.ndarray) -> float:
    onehot = np.eye(proba.shape[1])[y_idx]
    return float(np.mean(np.sum((proba - onehot) ** 2, axis=1)))


def group_bootstrap_ci(stat, n_rows: int, groups, n_boot: int = 1000, seed: int = 7, alpha: float = 0.05):
    """Percentile CI of stat(idx) resampling whole groups. Returns None when too small."""
    groups = np.asarray(groups if groups is not None else np.arange(n_rows))
    uniq = np.unique(groups)
    if n_rows < MIN_N or len(uniq) < MIN_GROUPS:
        return None
    members = {g: np.flatnonzero(groups == g) for g in uniq}
    rng = np.random.default_rng(seed)
    vals = []
    for _ in range(n_boot):
        idx = np.concatenate([members[g] for g in rng.choice(uniq, size=len(uniq), replace=True)])
        vals.append(stat(idx))
    lo, hi = np.percentile(vals, [100 * alpha / 2, 100 * (1 - alpha / 2)])
    return [_r(lo), _r(hi)]


def multiclass_report(y_true, y_pred, labels, proba=None, groups=None, n_boot: int = 1000) -> dict:
    """Macro-F1, per-class P/R/F1, confusion matrix; Brier/ECE if proba (columns ordered as `labels`)."""
    li = {l: i for i, l in enumerate(labels)}
    yt = np.array([li[y] for y in y_true])
    yp = np.array([li[y] for y in y_pred])
    p, r, f, s = precision_recall_fscore_support(yt, yp, labels=range(len(labels)), zero_division=0)
    present = [i for i in range(len(labels)) if s[i] > 0]
    macro = lambda idx: f1_score(yt[idx], yp[idx], labels=present, average="macro", zero_division=0)  # noqa: E731
    out = {"n": len(yt), "macro_f1": _r(macro(np.arange(len(yt)))),
           "macro_f1_ci95": group_bootstrap_ci(macro, len(yt), groups, n_boot),
           "macro_over": "classes present in y_true", "accuracy": _r(np.mean(yt == yp)),
           "per_class": {labels[i]: {"precision": _r(p[i]), "recall": _r(r[i]), "f1": _r(f[i]), "support": int(s[i])}
                         for i in range(len(labels))},
           "confusion_matrix": {"labels": list(labels),
                                "rows_true_cols_pred": confusion_matrix(yt, yp, labels=range(len(labels))).tolist()}}
    if proba is not None:
        proba = np.asarray(proba, float)
        out["brier"] = _r(brier_multiclass(yt, proba))
        out["ece"] = _r(ece(proba.max(1), proba.argmax(1) == yt))
    return out


def choose_threshold(y_fraud, score, max_legit_fpr: float = 0.05) -> dict:
    """VALIDATION ONLY. Lowest threshold whose legitimate FPR <= max_legit_fpr (max recall under an FPR cap)."""
    y, s = np.asarray(y_fraud, bool), np.asarray(score, float)
    if not (~y).any() or not y.any():
        return {"threshold": None, "reason": "validation needs both legitimate and fraud examples"}
    best = None
    for t in np.unique(s)[::-1]:
        fpr = float(np.mean(s[~y] >= t))
        if fpr <= max_legit_fpr:
            best = t
        else:
            break
    if best is None:
        return {"threshold": None, "reason": f"no threshold reaches legit FPR <= {max_legit_fpr}"}
    return {"threshold": _r(best), "max_legit_fpr": max_legit_fpr, "chosen_on": "validation",
            "validation_legit_fpr": _r(np.mean(s[~y] >= best)), "validation_fraud_recall": _r(np.mean(s[y] >= best))}


def risk_report(y_fraud, score, threshold: float | None, groups=None, n_boot: int = 1000) -> dict:
    """Binary 'needs-attention' view: legitimate FPR, fraud FNR, precision at a frozen threshold, AUPRC, Brier, ECE."""
    y, s = np.asarray(y_fraud, bool), np.asarray(score, float)
    out = {"n": len(y), "n_fraud": int(y.sum()), "n_legit": int((~y).sum()),
           "auprc": _r(average_precision_score(y, s)) if y.any() and (~y).any() else None,
           "brier": _r(np.mean((s - y) ** 2)), "ece": _r(ece(np.where(s >= 0.5, s, 1 - s), (s >= 0.5) == y))}
    if threshold is not None:
        pred = s >= threshold
        out.update({"threshold": threshold,
                    "legit_fpr": _r(np.mean(pred[~y])) if (~y).any() else None,
                    "fraud_fnr": _r(np.mean(~pred[y])) if y.any() else None,
                    "precision_at_threshold": _r(np.mean(y[pred])) if pred.any() else None,
                    "flagged": int(pred.sum())})
        fpr = lambda idx: np.mean(pred[idx][~y[idx]]) if (~y[idx]).any() else 0.0  # noqa: E731
        out["legit_fpr_ci95"] = group_bootstrap_ci(fpr, len(y), groups, n_boot)
    return out


def multilabel_report(Y_true, P, labels, thresholds) -> dict:
    """Indicators: per-label P/R/F1/AP at frozen per-label thresholds, plus micro/macro F1."""
    Y, P = np.asarray(Y_true, int), np.asarray(P, float)
    th = np.array([thresholds[l] for l in labels])
    pred = (P >= th).astype(int)
    per = {}
    for j, l in enumerate(labels):
        p, r, f, _ = precision_recall_fscore_support(Y[:, j], pred[:, j], average="binary", zero_division=0)
        per[l] = {"precision": _r(p), "recall": _r(r), "f1": _r(f), "support": int(Y[:, j].sum()),
                  "ap": _r(average_precision_score(Y[:, j], P[:, j])) if 0 < Y[:, j].sum() < len(Y) else None}
    present = [j for j in range(len(labels)) if Y[:, j].sum() > 0]
    return {"n": len(Y), "micro_f1": _r(f1_score(Y, pred, average="micro", zero_division=0)),
            "macro_f1_present": _r(np.mean([per[labels[j]]["f1"] for j in present])) if present else None,
            "per_label": per}


def slices(rows: list[dict], y_true, y_pred, labels, by: tuple[str, ...] = ("language", "channel", "scenario")) -> dict:
    out = {}
    for key in by:
        idx = defaultdict(list)
        for i, r in enumerate(rows):
            idx[r.get(key, "unknown")].append(i)
        out[key] = {v: {"n": len(ix), "macro_f1": multiclass_report([y_true[i] for i in ix], [y_pred[i] for i in ix], labels,
                                                                    n_boot=0)["macro_f1"],
                        "accuracy": _r(np.mean([y_true[i] == y_pred[i] for i in ix])),
                        "note": "n < 30: indicative only" if len(ix) < MIN_N else None}
                    for v, ix in sorted(idx.items())}
    return out


def robustness(parent_pred: dict[str, str], child_rows: list[dict], child_pred: dict[str, str], y_parent: dict[str, str]) -> dict:
    """Prediction stability on label-preserving variants (adversarial_challenge tier)."""
    by_kind = defaultdict(lambda: [0, 0, 0])  # n, same_as_parent, correct
    for r in child_rows:
        pid = r["origin"]["parent_id"]
        k = r["origin"].get("perturbation", r["origin"]["kind"])
        by_kind[k][0] += 1
        by_kind[k][1] += child_pred[r["id"]] == parent_pred[pid]
        by_kind[k][2] += child_pred[r["id"]] == y_parent[pid]
    return {k: {"n": n, "consistency_with_parent": _r(s / n), "accuracy": _r(c / n)} for k, (n, s, c) in sorted(by_kind.items())}
