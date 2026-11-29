"""TF-IDF + linear baselines for NETRA-BEC 0.3 (Task A phishing; Tasks B/C intent + indicators).

  python -m netra_bec.v3.baselines --data data/netra-bec-v3 --out reports/netra-bec-v3/baselines.json

Thresholds are chosen on validation only. Test sets are scored once.
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

import numpy as np
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from sklearn.pipeline import FeatureUnion

from netra_gold.metrics import choose_threshold, multiclass_report, multilabel_report, risk_report
from netra_gold.schema_v2 import INDICATORS, INTENTS


def read(p: Path) -> list[dict]:
    return [json.loads(l) for l in p.read_text(encoding="utf-8").split("\n") if l.strip()]


def vec(kind: str):
    word = TfidfVectorizer(analyzer="word", ngram_range=(1, 2), min_df=2, sublinear_tf=True, max_features=200000)
    char = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True, max_features=300000)
    return {"word": word, "char": char, "word+char": FeatureUnion([("w", word), ("c", char)])}[kind]


def phishing(data: Path) -> dict:
    tr, va = read(data / "train.jsonl"), read(data / "validation.jsonl")
    tests = {"test_in_source": read(data / "test_in_source.jsonl"), "test_heldout_source_trec7": read(data / "test_heldout_source.jsonl")}
    y = lambda rs: np.array([r["label"] == "phishing" for r in rs])  # noqa: E731
    out = {}
    for kind in ("word", "char", "word+char"):
        t0 = time.time()
        v = vec(kind)
        X = v.fit_transform([r["text"] for r in tr])
        clf = LogisticRegression(max_iter=3000, C=4.0, class_weight="balanced").fit(X, y(tr))
        sv = clf.predict_proba(v.transform([r["text"] for r in va]))[:, 1]
        th = choose_threshold(y(va), sv, max_legit_fpr=0.01)
        res = {"train_seconds": round(time.time() - t0, 1), "threshold": th,
               "validation": risk_report(y(va), sv, th["threshold"])}
        for name, rs in tests.items():
            t1 = time.time()
            s = clf.predict_proba(v.transform([r["text"] for r in rs]))[:, 1]
            res[name] = risk_report(y(rs), s, th["threshold"]) | {
                "at_0.5": multiclass_report(["phishing" if b else "benign" for b in y(rs)],
                                            ["phishing" if q >= 0.5 else "benign" for q in s], ["benign", "phishing"]),
                "ms_per_record": round(1000 * (time.time() - t1) / len(rs), 3)}
            if name.startswith("test_in"):
                res[name]["per_source"] = {src: risk_report(y([r for r in rs if r["source"] == src]),
                                                            s[[r["source"] == src for r in rs]], th["threshold"])
                                           for src in sorted({r["source"] for r in rs})}
        out[kind] = res
        print(kind, json.dumps({k: (v["auprc"], v.get("legit_fpr"), v.get("fraud_fnr")) for k, v in res.items() if isinstance(v, dict) and "auprc" in v}))
    # leave-one-source-out (word+char), using every split
    allrows = tr + va + tests["test_in_source"] + tests["test_heldout_source_trec7"]
    loso = {}
    for src in ("trec5", "trec6", "trec7"):
        a = [r for r in allrows if r["source"] != src]
        b = [r for r in allrows if r["source"] == src]
        v = vec("word+char")
        clf = LogisticRegression(max_iter=3000, C=4.0, class_weight="balanced").fit(v.fit_transform([r["text"] for r in a]), y(a))
        s = clf.predict_proba(v.transform([r["text"] for r in b]))[:, 1]
        loso[src] = risk_report(y(b), s, 0.5) | {"note": "threshold 0.5 (no source-specific tuning)"}
        print("loso", src, loso[src]["auprc"], loso[src]["legit_fpr"], loso[src]["fraud_fnr"])
    out["leave_one_source_out_word+char"] = loso
    return out


def intent(data: Path) -> dict:
    tr, va = read(data / "train.jsonl"), read(data / "validation.jsonl")
    tests = {"test_generated_unseen_families": read(data / "test_generated.jsonl"), "eval_calibration_drafts": read(data / "eval_calibration.jsonl")}
    out = {}
    for kind in ("word", "char", "word+char"):
        v = vec(kind)
        v.set_params(**({"min_df": 1} if kind != "word+char" else {"w__min_df": 1, "c__min_df": 1}))
        X = v.fit_transform([r["text"] for r in tr])
        ci = LogisticRegression(max_iter=3000, C=10.0, class_weight="balanced").fit(X, [r["intent"] for r in tr])
        Y = np.array([[i in r["indicators"] for i in INDICATORS] for r in tr], int)
        heads = [LogisticRegression(max_iter=3000, C=10.0, class_weight="balanced").fit(X, Y[:, j]) for j in range(len(INDICATORS))]
        Xv = v.transform([r["text"] for r in va])
        Pv = np.column_stack([h.predict_proba(Xv)[:, 1] for h in heads])
        th = {}
        for j, name in enumerate(INDICATORS):
            yv = np.array([name in r["indicators"] for r in va])
            if yv.any() and (~yv).any():
                cands = np.linspace(0.1, 0.9, 17)
                f1 = [((Pv[:, j] >= t) & yv).sum() * 2 / max(1, (Pv[:, j] >= t).sum() + yv.sum()) for t in cands]
                th[name] = float(cands[int(np.argmax(f1))])
            else:
                th[name] = 0.5
        res = {"indicator_thresholds_from_validation": th}
        for name, rs in tests.items():
            X2 = v.transform([r["text"] for r in rs])
            pi = list(ci.predict(X2))
            P = np.column_stack([h.predict_proba(X2)[:, 1] for h in heads])
            res[name] = {"intent": multiclass_report([r["intent"] for r in rs], pi, list(INTENTS)),
                         "indicators": multilabel_report([[i in r["indicators"] for i in INDICATORS] for r in rs], P, list(INDICATORS), th)}
        out[kind] = res
        print(kind, {n: (r["intent"]["macro_f1"], r["indicators"]["micro_f1"]) for n, r in res.items() if n != "indicator_thresholds_from_validation"})
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    rep = {"task_a_phishing_public_meajor": phishing(a.data / "phishing"), "task_bc_intent_indicators_synthetic": intent(a.data / "intent")}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(rep, indent=2) + "\n")


if __name__ == "__main__":
    main()
