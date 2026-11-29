"""Family-grouped bootstrap CIs for the stored v0.1 synthetic-test predictions (no training).

Usage (from ml/): .venv/bin/python audit/reanalyse_ci.py --out reports/audit/grouped_ci_v0.1.json
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from netra_bec.labels import LABELS  # noqa: E402
from netra_gold.metrics import group_bootstrap_ci, multiclass_report  # noqa: E402

LEGIT = "legitimate_business"


def rows(path: Path, field: str):
    out = []
    for l in path.read_text().splitlines():
        if l.strip():
            r = json.loads(l)
            out.append((r["id"], r["label"], r["pred"] if field == "pred" else r["scam_type"]["choice"]))
    return out


def tfidf_rows():
    from sklearn.feature_extraction.text import TfidfVectorizer
    from sklearn.linear_model import LogisticRegression
    from netra_bec.dataset import load_all
    d = load_all(Path("data/netra-fraud-v0.1"))
    v = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    clf = LogisticRegression(max_iter=2000, C=4.0, random_state=42).fit(v.fit_transform([r["text"] for r in d["train"]]),
                                                                        [r["label"] for r in d["train"]])
    return [(r["id"], r["label"], p) for r, p in zip(d["test"], clf.predict(v.transform([r["text"] for r in d["test"]])))]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    test = {json.loads(l)["id"]: json.loads(l) for l in Path("data/netra-fraud-v0.1/test.jsonl").read_text().splitlines() if l.strip()}
    systems = {"netra_bec_v0.1": rows(Path("reports/netra-bec-v0.1/predictions_test.jsonl"), "pred"),
               "tfidf_v0.1": tfidf_rows(),
               "laya_english": rows(Path("laya-eval/results/test.jsonl"), "laya")}
    out = {"note": "Groups = scenario families of the synthetic v0.1 test split; CIs resample whole families "
                   "(rows within a family share a template). Synthetic data only: not evidence of real-world performance.",
           "systems": {}}
    for name, rs in systems.items():
        ids = [i for i, _, _ in rs]
        groups = np.array([test[i]["scenario_id"] for i in ids])
        y = np.array([t for _, t, _ in rs])
        p = np.array([q for _, _, q in rs])
        rep = multiclass_report(list(y), list(p), LABELS, groups=groups, n_boot=2000)
        legit = y == LEGIT
        fpr = lambda idx: float(np.mean(p[idx][legit[idx]] != LEGIT)) if legit[idx].any() else 0.0  # noqa: E731
        out["systems"][name] = {"n": len(y), "families": int(len(set(groups))), "legit_families": int(len(set(groups[legit]))),
                                "macro_f1": rep["macro_f1"], "macro_f1_ci95": rep["macro_f1_ci95"],
                                "legit_fpr": round(float(np.mean(p[legit] != LEGIT)), 4),
                                "legit_fpr_ci95": group_bootstrap_ci(fpr, len(y), groups, 2000)}
    a.out.write_text(json.dumps(out, indent=2) + "\n")
    print(json.dumps(out, indent=2))


if __name__ == "__main__":
    main()
