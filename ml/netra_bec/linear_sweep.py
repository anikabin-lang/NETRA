"""Linear baseline sweep on synthetic dataset v0.1 (selection on VALIDATION only).

Usage (from ml/): .venv/bin/python -m netra_bec.linear_sweep --out reports/linear-sweep-v0.1

Features: char n-grams, word n-grams, both. Classifiers: logistic regression,
linear SVM (calibrated). Regularisation C and class balancing. One configuration
is chosen by validation macro-F1 and scored once on the v0.1 test split.

Status: synthetic-label evaluation; the v0.1 test split has been inspected during
earlier work, so it is NOT blind. Results are for pipeline readiness and must
not be used to promote a model (D-035).
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np
from sklearn.calibration import CalibratedClassifierCV
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import f1_score
from sklearn.pipeline import FeatureUnion
from sklearn.svm import LinearSVC

from .dataset import load_all
from .evaluate import ece
from .labels import LABEL2ID
from .modeling import label_ids, metrics

LEGIT = LABEL2ID["legitimate_business"]


def feats(kind):
    c = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    w = TfidfVectorizer(analyzer="word", ngram_range=(1, 2), min_df=1, sublinear_tf=True)
    return {"char": c, "word": w, "char+word": FeatureUnion([("c", c), ("w", w)])}[kind]


def model(kind, C, cw):
    if kind == "logreg":
        return LogisticRegression(max_iter=3000, C=C, class_weight=cw, random_state=0)
    return CalibratedClassifierCV(LinearSVC(C=C, class_weight=cw, random_state=0), cv=3)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    d = load_all(Path("data/netra-fraud-v0.1"))
    tr, va, te = d["train"], d["validation"], d["test"]
    ytr, yva, yte = label_ids(tr), label_ids(va), label_ids(te)
    grid = []
    for f in ("char", "word", "char+word"):
        for m in ("logreg", "linsvm"):
            for C in (0.25, 1.0, 4.0, 16.0):
                for cw in (None, "balanced"):
                    vec = feats(f)
                    clf = model(m, C, cw).fit(vec.fit_transform([r["text"] for r in tr]), ytr)
                    pv = clf.predict(vec.transform([r["text"] for r in va]))
                    grid.append({"features": f, "model": m, "C": C, "class_weight": cw,
                                 "val_macro_f1": round(float(f1_score(yva, pv, average="macro")), 4),
                                 "val_legit_fp_rate": round(float(np.mean(pv[np.array(yva) == LEGIT] != LEGIT)), 4)})
    best = max(grid, key=lambda g: (g["val_macro_f1"], -g["val_legit_fp_rate"]))
    vec = feats(best["features"])
    clf = model(best["model"], best["C"], best["class_weight"]).fit(vec.fit_transform([r["text"] for r in tr]), ytr)
    P = clf.predict_proba(vec.transform([r["text"] for r in te]))
    pred = P.argmax(1)
    yte_a = np.array(yte)
    test = {**metrics(yte, pred.tolist()), "ece": ece(P, yte),
            "legit_false_positive_rate": round(float(np.mean(pred[yte_a == LEGIT] != LEGIT)), 4),
            "fraud_false_negative_rate": round(float(np.mean(pred[yte_a != LEGIT] == LEGIT)), 4)}
    a.out.mkdir(parents=True, exist_ok=True)
    rep = {"status": "synthetic-label evaluation; v0.1 test NOT blind; not for promotion (D-035)",
           "grid_size": len(grid), "selected_on_validation": best, "test_once": test,
           "top5_by_validation": sorted(grid, key=lambda g: -g["val_macro_f1"])[:5],
           "reference_previous_tfidf": {"features": "char", "model": "logreg", "C": 4.0, "test_macro_f1": 0.8501, "test_legit_fp_rate": 0.6}}
    (a.out / "linear_sweep.json").write_text(json.dumps(rep, indent=2) + "\n")
    print(json.dumps({"selected": best, "test_macro_f1": test["macro_f1"], "test_legit_fp": test["legit_false_positive_rate"],
                      "test_fraud_fn": test["fraud_false_negative_rate"], "ece": test["ece"]}, indent=2))


if __name__ == "__main__":
    main()
