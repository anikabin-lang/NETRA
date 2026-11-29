"""Consolidated comparison on NETRA synthetic test split v0.1 (360 records, the
same file NETRA-BEC v0.1 was evaluated on; SHA-256 verified separately).

Systems: TF-IDF + logistic regression, NETRA-BEC v0.1, Laya English (Node,
@receptron/laya), Laya multilingual (Python reference). Everything is recomputed
from stored predictions with the same metric code. Synthetic-label evaluation.

Usage (from ml/): .venv/bin/python laya-eval/compare_all.py --out reports/model-comparison-v0.1
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from netra_bec.dataset import load_all  # noqa: E402
from netra_bec.evaluate import ece  # noqa: E402
from netra_bec.labels import LABEL2ID, LABELS  # noqa: E402
from netra_bec.modeling import label_ids, metrics  # noqa: E402

LEGIT = LABEL2ID["legitimate_business"]


def summarise(name: str, ids: list[str], P: np.ndarray, test: list[dict], resources: dict) -> dict:
    by_id = {r["id"]: r for r in test}
    rows = [by_id[i] for i in ids]
    y = np.array(label_ids(rows))
    pred = P.argmax(1)
    m = metrics(y.tolist(), pred.tolist())
    legit, fraud = y == LEGIT, y != LEGIT
    langs = {}
    for lang in sorted({r["language"] for r in rows}):
        idx = np.array([r["language"] == lang for r in rows])
        lm = metrics(y[idx].tolist(), pred[idx].tolist())
        langs[lang] = {"n": int(idx.sum()), "accuracy": lm["accuracy"], "macro_f1": lm["macro_f1"]}
    return {
        "system": name, "n": len(rows), "accuracy": m["accuracy"], "macro_f1": m["macro_f1"],
        "per_class": {c: {"precision": v["precision"], "recall": v["recall"]} for c, v in m["per_class"].items()},
        "confusion_matrix": m["confusion_matrix"]["rows_true_cols_pred"],
        "legit_false_positive_rate": round(float((pred[legit] != LEGIT).mean()), 4),
        "fraud_false_negative_rate": round(float((pred[fraud] == LEGIT).mean()), 4),
        "ece": ece(P, y.tolist()),
        "by_language": langs,
        "resources": resources,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    data = load_all(Path("data/netra-fraud-v0.1"))
    test = data["test"]
    ids = [r["id"] for r in test]
    systems = []

    # TF-IDF (refit deterministically, same settings as evaluate.py)
    from sklearn.feature_extraction.text import TfidfVectorizer
    from sklearn.linear_model import LogisticRegression
    vec = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    clf = LogisticRegression(max_iter=2000, C=4.0, random_state=42)
    clf.fit(vec.fit_transform([r["text"] for r in data["train"]]), label_ids(data["train"]))
    bench = json.loads(Path("reports/netra-bec-v0.1/benchmark_tfidf.json").read_text())
    systems.append(summarise("TF-IDF + logistic regression (trained on v0.1 train)", ids,
                             clf.predict_proba(vec.transform([r["text"] for r in test])), test,
                             {"latency_ms": bench["latency_ms"], "peak_rss_mb": bench["peak_rss_mb"], "runtime": "scikit-learn, CPU, 1 thread"}))

    # NETRA-BEC v0.1 (stored test predictions from evaluate.py)
    preds = {json.loads(l)["id"]: json.loads(l) for l in Path("reports/netra-bec-v0.1/predictions_test.jsonl").read_text().splitlines()}
    P = np.array([[preds[i]["probs"][c] for c in LABELS] for i in ids])
    bench = json.loads(Path("reports/netra-bec-v0.1/benchmark_netra-bec.json").read_text())
    systems.append(summarise("NETRA-BEC v0.1 (fine-tuned XLM-R Base; test blind at evaluation time)", ids, P, test,
                             {"latency_ms": bench["latency_ms"], "peak_rss_mb": bench["peak_rss_mb"], "runtime": "ONNX Runtime CPU, 4 threads"}))

    # Laya runs
    for label, path, runtime in [
        ("Laya English zero-shot (@receptron/laya 0.2.0, receptron/laya-onnx@d42786b)", "laya-eval/results/test.jsonl",
         "onnxruntime-node CPU, 4 intra-op threads, Node 26.7.0"),
        ("Laya multilingual zero-shot (Python reference, convaiinnovations/laya@246177e multilingual/)", "laya-eval/results/ml_test.jsonl",
         "PyTorch CPU, 4 threads (Node package cannot load this checkpoint)"),
    ]:
        rows = {json.loads(l)["id"]: json.loads(l) for l in Path(path).read_text().splitlines() if l.strip()}
        P = np.array([[rows[i]["scam_type"]["probabilities"][c] for c in LABELS] for i in ids])
        meta = json.loads(Path(path).with_suffix(".meta.json").read_text())
        systems.append(summarise(label, ids, P, test, {"latency_ms": meta["latency_ms"], "peak_rss_mb": meta["peak_rss_mb"],
                                                        "runtime": runtime, "note": "latency is per call with 4 questions"}))

    a.out.mkdir(parents=True, exist_ok=True)
    report = {"evaluation_type": "synthetic-label evaluation on NETRA test split v0.1 (360 records, 12 held-out scenario families; labels machine-generated, not human-reviewed)",
              "systems": systems}
    (a.out / "comparison.json").write_text(json.dumps(report, indent=2) + "\n")
    lines = ["| System | Accuracy | Macro-F1 | Legit FP rate | Fraud FN rate | ECE | en macro-F1 | hi-Latn macro-F1 | p50 latency (ms) | Peak RSS (MB) |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    for s in systems:
        lines.append(f"| {s['system']} | {s['accuracy']} | {s['macro_f1']} | {s['legit_false_positive_rate']} | {s['fraud_false_negative_rate']} | "
                     f"{s['ece']} | {s['by_language']['en']['macro_f1']} | {s['by_language']['hi-Latn']['macro_f1']} | "
                     f"{s['resources']['latency_ms']['p50']} | {s['resources']['peak_rss_mb']} |")
    (a.out / "comparison.md").write_text("\n".join(lines) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
