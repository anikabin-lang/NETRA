"""Score Laya zero-shot outputs against NETRA's (synthetic, unreviewed) labels.

Usage (from ml/):
    .venv/bin/python laya-eval/score.py --val laya-eval/results/validation.jsonl \
        --test laya-eval/results/test.jsonl --out reports/laya-eval-v0.1

Uses the same metric code as NETRA-BEC (`netra_bec.modeling.metrics`) so numbers
are comparable. The routing threshold for question D is chosen on the
validation split only, then applied unchanged to test.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from netra_bec.labels import LABEL2ID, LABELS  # noqa: E402
from netra_bec.modeling import metrics  # noqa: E402

LEGIT = LABEL2ID["legitimate_business"]


def load(path: Path) -> list[dict]:
    return [json.loads(l) for l in path.read_text().splitlines() if l.strip()]


def probs_matrix(rows: list[dict]) -> np.ndarray:
    return np.array([[r["scam_type"]["probabilities"][c] for c in LABELS] for r in rows], dtype=float)


def ece(probs: np.ndarray, y: np.ndarray, bins: int = 10) -> float:
    conf, correct = probs.max(1), probs.argmax(1) == y
    total = 0.0
    for lo in np.linspace(0, 1, bins, endpoint=False):
        m = (conf > lo) & (conf <= lo + 1 / bins)
        if m.any():
            total += m.mean() * abs(correct[m].mean() - conf[m].mean())
    return round(float(total), 4)


def binary_ece(p_true: np.ndarray, y: np.ndarray, bins: int = 10) -> float:
    total = 0.0
    for lo in np.linspace(0, 1, bins, endpoint=False):
        m = (p_true > lo) & (p_true <= lo + 1 / bins) if lo > 0 else (p_true >= lo) & (p_true <= lo + 1 / bins)
        if m.any():
            total += m.mean() * abs(y[m].mean() - p_true[m].mean())
    return round(float(total), 4)


def auc(scores: np.ndarray, y: np.ndarray) -> float:
    """ROC AUC via the rank statistic (no sklearn dependency needed)."""
    pos, neg = scores[y == 1], scores[y == 0]
    if len(pos) == 0 or len(neg) == 0:
        return float("nan")
    greater = (pos[:, None] > neg[None, :]).sum() + 0.5 * (pos[:, None] == neg[None, :]).sum()
    return round(float(greater / (len(pos) * len(neg))), 4)


def binary_rates(y_fraud: np.ndarray, pred_fraud: np.ndarray) -> dict:
    legit, fraud = y_fraud == 0, y_fraud == 1
    return {
        "false_positive_rate_legit": round(float(pred_fraud[legit].mean()), 4),
        "false_negative_rate_fraud": round(float((~pred_fraud[fraud]).mean()), 4),
        "false_positives": int(pred_fraud[legit].sum()),
        "false_negatives": int((~pred_fraud[fraud]).sum()),
    }


def evaluate(rows: list[dict]) -> dict:
    y = np.array([LABEL2ID[r["label"]] for r in rows])
    P = probs_matrix(rows)
    pred = P.argmax(1)
    y_fraud = (y != LEGIT).astype(int)
    susp = np.array([r["suspiciousness"]["score"] for r in rows])  # 0..3
    verify = np.array([r["needs_verification"]["noul"] for r in rows])
    out = {
        "A_scam_type_choice": {**metrics(y.tolist(), pred.tolist()), "ece": ece(P, y),
                               "fraud_vs_legit": binary_rates(y_fraud, pred != LEGIT)},
        "B_suspiciousness_score": {
            "mean_score_legit": round(float(susp[y == LEGIT].mean()), 3),
            "mean_score_fraud": round(float(susp[y != LEGIT].mean()), 3),
            "auc_fraud_vs_legit": auc(susp, y_fraud),
            "at_threshold_1.5": binary_rates(y_fraud, susp >= 1.5),
        },
        "C_needs_verification_noul": {
            "mean_p_legit": round(float(verify[y == LEGIT].mean()), 3),
            "mean_p_fraud": round(float(verify[y != LEGIT].mean()), 3),
            "auc_fraud_vs_legit": auc(verify, y_fraud),
            "calibration_ece_vs_fraud_label": binary_ece(verify, y_fraud),
            "at_0.5": binary_rates(y_fraud, verify >= 0.5),
        },
        "D_ambiguous_noul": {
            "mean_p_when_A_correct": round(float(np.mean([r["ambiguous"]["noul"] for r, ok in zip(rows, pred == y) if ok] or [np.nan])), 3),
            "mean_p_when_A_wrong": round(float(np.mean([r["ambiguous"]["noul"] for r, ok in zip(rows, pred == y) if not ok] or [np.nan])), 3),
            "auc_predicts_A_error": auc(np.array([r["ambiguous"]["noul"] for r in rows]), (pred != y).astype(int)),
        },
        "answer_confidence_A": {
            "mean_when_correct": round(float(P.max(1)[pred == y].mean()), 3) if (pred == y).any() else None,
            "mean_when_wrong": round(float(P.max(1)[pred != y].mean()), 3) if (pred != y).any() else None,
            "auc_predicts_A_error_inverse": auc(-P.max(1), (pred != y).astype(int)),
        },
        "by_language": {},
        # Summed over the four question sequences; NOT a truncation signal (see truncation_check.mjs).
        "input_tokens_all_questions": {"max": int(max(r.get("input_tokens_all_questions", r.get("input_tokens", 0)) for r in rows)),
                                       "median": int(np.median([r.get("input_tokens_all_questions", r.get("input_tokens", 0)) for r in rows]))},
    }
    for lang in sorted({r["language"] for r in rows}):
        idx = [i for i, r in enumerate(rows) if r["language"] == lang]
        m = metrics(y[idx].tolist(), pred[idx].tolist())
        out["by_language"][lang] = {"n": len(idx), "accuracy": m["accuracy"], "macro_f1": m["macro_f1"]}
    return out


def routing(val: list[dict], test: list[dict], target_auto_accuracy: float = 0.95) -> dict:
    """Pick the lowest answer_confidence threshold whose auto-accepted VALIDATION
    cases reach the target accuracy; report coverage and accuracy on TEST."""
    def stats(rows, t):
        P = probs_matrix(rows)
        y = np.array([LABEL2ID[r["label"]] for r in rows])
        conf, ok = P.max(1), P.argmax(1) == y
        auto = conf >= t
        return {"threshold": round(float(t), 3), "auto_coverage": round(float(auto.mean()), 3),
                "auto_accuracy": round(float(ok[auto].mean()), 3) if auto.any() else None,
                "routed_to_human": int((~auto).sum())}
    chosen = None
    for t in sorted({round(float(x), 3) for x in probs_matrix(val).max(1)}):
        s = stats(val, t)
        if s["auto_accuracy"] is not None and s["auto_accuracy"] >= target_auto_accuracy:
            chosen = t
            break
    if chosen is None:
        return {"target_auto_accuracy": target_auto_accuracy, "result": "no threshold reaches the target on validation"}
    return {"target_auto_accuracy": target_auto_accuracy, "validation": stats(val, chosen), "test": stats(test, chosen)}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--val", type=Path, required=True)
    ap.add_argument("--test", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    val, test = load(a.val), load(a.test)
    report = {
        "evaluation_type": "synthetic-label evaluation (labels machine-generated, not human-reviewed)",
        "model": json.loads(a.test.with_suffix(".meta.json").read_text()),
        "validation": evaluate(val),
        "test": evaluate(test),
        "human_review_routing_from_A_confidence": routing(val, test),
    }
    trunc = a.test.with_name(a.test.stem + ".truncation.json")
    report["evidence_truncation_measured"] = (json.loads(trunc.read_text())["summary"] if trunc.exists()
                                              else "not measured (run truncation_check.mjs)")
    a.out.mkdir(parents=True, exist_ok=True)
    (a.out / "laya_evaluation.json").write_text(json.dumps(report, indent=2) + "\n")
    t = report["test"]["A_scam_type_choice"]
    print(json.dumps({"test_accuracy": t["accuracy"], "test_macro_f1": t["macro_f1"], "ece": t["ece"],
                      "fraud_vs_legit": t["fraud_vs_legit"], "routing": report["human_review_routing_from_A_confidence"]}, indent=2))


if __name__ == "__main__":
    main()
