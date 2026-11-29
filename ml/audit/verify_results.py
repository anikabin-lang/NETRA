"""Recompute every previously reported ML number from stored artefacts and compare.

Usage (from ml/): .venv/bin/python audit/verify_results.py --out reports/audit/verified_results.json

Nothing here trains a model. TF-IDF baselines are refit deterministically (same
settings as netra_bec.evaluate). Each check reports claimed vs recomputed values.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from netra_bec.dataset import load_all  # noqa: E402
from netra_bec.labels import LABEL2ID, LABELS  # noqa: E402
from netra_bec.modeling import label_ids, metrics  # noqa: E402

LEGIT = LABEL2ID["legitimate_business"]


def rates(y, pred):
    y, pred = np.array(y), np.array(pred)
    return round(float(np.mean(pred[y == LEGIT] != LEGIT)), 4), round(float(np.mean(pred[y != LEGIT] == LEGIT)), 4)


def from_predictions(path: Path, field="pred"):
    rows = [json.loads(l) for l in path.read_text().splitlines() if l.strip()]
    y = [LABEL2ID[r["label"]] for r in rows]
    p = [LABEL2ID[r[field]] for r in rows] if field == "pred" else [LABEL2ID[r["scam_type"]["choice"]] for r in rows]
    m = metrics(y, p)
    fpr, fnr = rates(y, p)
    return {"n": len(rows), "macro_f1": m["macro_f1"], "accuracy": m["accuracy"], "legit_fpr": fpr, "fraud_fnr": fnr}


def tfidf(version: str):
    from sklearn.feature_extraction.text import TfidfVectorizer
    from sklearn.linear_model import LogisticRegression
    d = load_all(Path(f"data/netra-fraud-{version}"))
    v = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    clf = LogisticRegression(max_iter=2000, C=4.0, random_state=42).fit(v.fit_transform([r["text"] for r in d["train"]]), label_ids(d["train"]))
    y = label_ids(d["test"])
    p = clf.predict(v.transform([r["text"] for r in d["test"]])).tolist()
    m = metrics(y, p)
    fpr, fnr = rates(y, p)
    return {"n": len(y), "macro_f1": m["macro_f1"], "accuracy": m["accuracy"], "legit_fpr": fpr, "fraud_fnr": fnr}


def vision(path: Path):
    d = json.loads(path.read_text())
    fields = ("document_type", "bank_account", "ifsc", "requests_bank_change")
    ok = {f: 0 for f in fields}
    allc = 0
    for o in d["outputs"]:
        m = re.search(r"\{.*\}", o["raw"], re.S)
        p = json.loads(m.group(0)) if m else {}
        hits = [str(p.get(f)).strip().lower() == str(o["gold"][f]).strip().lower() for f in fields]
        for f, h in zip(fields, hits):
            ok[f] += h
        allc += all(hits)
    n = len(d["outputs"])
    return {"n": n, **{f: round(ok[f] / n, 4) for f in fields}, "all_fields": round(allc / n, 4)}


def dataset_hashes(version: str):
    meta = json.loads(Path(f"artifacts/netra-bec-{version}/training_meta.json").read_text())
    return {name: hashlib.sha256(Path(f"data/netra-fraud-{version}/{name}").read_bytes()).hexdigest() == h
            for name, h in meta["dataset"]["sha256"].items()}


def check(name, claimed: dict, got: dict, tol=0.0006):
    status = all(abs(got[k] - v) <= tol for k, v in claimed.items())
    return {"check": name, "status": "MATCH" if status else "MISMATCH", "claimed": claimed, "recomputed": got}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    R = []
    R.append(check("NETRA-BEC v0.1 on synthetic v0.1 test (blind at the time)", {"macro_f1": 0.760, "legit_fpr": 0.9667},
                   from_predictions(Path("reports/netra-bec-v0.1/predictions_test.jsonl"))))
    R.append(check("NETRA-BEC v0.2 on synthetic v0.2 test (NOT blind)", {"macro_f1": 0.8745, "legit_fpr": 0.4167},
                   from_predictions(Path("reports/netra-bec-v0.2/predictions_test.jsonl"))))
    R.append(check("TF-IDF char LR on synthetic v0.1 test", {"macro_f1": 0.8501, "legit_fpr": 0.60}, tfidf("v0.1")))
    R.append(check("TF-IDF char LR on synthetic v0.2 test (NOT blind)", {"macro_f1": 0.9551}, tfidf("v0.2")))
    R.append(check("Laya English zero-shot on v0.1 test", {"macro_f1": 0.5265, "legit_fpr": 0.40},
                   from_predictions(Path("laya-eval/results/test.jsonl"), field="laya")))
    R.append(check("Laya multilingual zero-shot on v0.1 test", {"macro_f1": 0.3384, "legit_fpr": 0.3833},
                   from_predictions(Path("laya-eval/results/ml_test.jsonl"), field="laya")))
    R.append(check("NETRA-Vision base, 60 held-out images", {"all_fields": 0.2833, "bank_account": 1.0, "requests_bank_change": 0.6833},
                   vision(Path("reports/netra-vision-v0.1/test60_base.json"))))
    R.append(check("NETRA-Vision adapter, 60 held-out images", {"all_fields": 0.7667, "bank_account": 0.9167, "requests_bank_change": 0.8167},
                   vision(Path("reports/netra-vision-v0.1/test60_adapter.json"))))
    hashes = {v: dataset_hashes(v) for v in ("v0.1", "v0.2")}
    out = {"checks": R, "dataset_files_match_training_metadata": hashes,
           "all_match": all(r["status"] == "MATCH" for r in R) and all(all(h.values()) for h in hashes.values())}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(out, indent=2) + "\n")
    for r in R:
        print(f"{r['status']:8s} {r['check']}: {r['recomputed']}")
    print("dataset hashes:", hashes, "| all_match:", out["all_match"])


if __name__ == "__main__":
    main()
