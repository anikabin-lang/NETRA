"""Evaluation harness for NFMD Gold v1 (pre-registered protocol: ml/gold/EVALUATION_PROTOCOL.md).

Usage:
    # real evaluation: model selection on validation; final scoring on the sealed blind test
    NETRA_BLIND_EVAL_CONFIRM=FINAL_EVALUATION_ONLY python -m netra_gold.evaluate_gold \
        --pool gold/work/pool.jsonl --blind gold/blind/nfmd-gold-v1-blind.jsonl --out reports/gold-v1
    # pipeline check only: uses machine-suggested labels, family-held-out pseudo splits, NO blind test
    python -m netra_gold.evaluate_gold --pool gold/drafts/nfmd-gold-v1-drafts.jsonl --dry-run --out reports/gold-v1-dryrun

Heads and systems:
  intent             TF-IDF char / word / char+word + logistic regression (selected on validation)
  indicators         one-vs-rest logistic regression per indicator (multi-label)
  case_assessment    text-only TF-IDF (to measure what text alone CANNOT decide; NETRA decides this with
                     deterministic context checks in Rust, evaluated end-to-end later)
  scenario_category  legacy systems trained on synthetic v0.1 data: TF-IDF and NETRA-BEC v0.1 (ONNX)
  laya (optional)    --laya-url http://127.0.0.1:8787 calls the shadow worker; outputs reported, never selected on blind
"""

from __future__ import annotations

import argparse
import hashlib
import json
import time
import urllib.request
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import classification_report, confusion_matrix, f1_score
from sklearn.pipeline import FeatureUnion

from .blind import assert_not_blind, load_blind_for_final_evaluation
from .labels import CASE_ASSESSMENTS, INDICATORS, INTENTS, SCENARIO_CATEGORIES
from .schema import load

FRAUD_LIKE = {"fraudulent", "suspicious_needs_verification"}


def text_of(r: dict) -> str:
    m = r["message"]
    head = f"From: {m.get('from_name')} <{m.get('from_address')}>\n" + (f"Subject: {m['subject']}\n" if m.get("subject") else "")
    return head + "\n" + m["body"]


def labels(r: dict, dry_run: bool) -> dict:
    return r["suggested_labels"] if dry_run else r["gold"]


def ece(P: np.ndarray, y: np.ndarray, bins: int = 10) -> float:
    conf, ok = P.max(1), P.argmax(1) == y
    t = 0.0
    for lo in np.linspace(0, 1, bins, endpoint=False):
        m = (conf > lo) & (conf <= lo + 1 / bins)
        if m.any():
            t += m.mean() * abs(ok[m].mean() - conf[m].mean())
    return round(float(t), 4)


def multiclass_report(y: list[str], pred: list[str], classes: tuple[str, ...], P: np.ndarray | None, rows: list[dict]) -> dict:
    rep = classification_report(y, pred, labels=list(classes), output_dict=True, zero_division=0)
    out = {"n": len(y), "macro_f1": round(float(f1_score(y, pred, labels=list(classes), average="macro", zero_division=0)), 4),
           "accuracy": round(float(np.mean(np.array(y) == np.array(pred))), 4),
           "per_class": {c: {k: round(float(rep[c][k]), 4) for k in ("precision", "recall", "support")} for c in classes},
           "confusion_matrix": {"labels": list(classes), "rows_true_cols_pred": confusion_matrix(y, pred, labels=list(classes)).tolist()}}
    if P is not None:
        idx = {c: i for i, c in enumerate(classes)}
        out["ece"] = ece(P, np.array([idx[v] for v in y]))
    by_lang = defaultdict(list)
    for i, r in enumerate(rows):
        by_lang[r["language"]].append(i)
    out["by_language"] = {lang: round(float(f1_score([y[i] for i in ix], [pred[i] for i in ix], labels=list(classes),
                                                     average="macro", zero_division=0)), 4) for lang, ix in sorted(by_lang.items())}
    return out


def featurizer(kind: str):
    char = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    word = TfidfVectorizer(analyzer="word", ngram_range=(1, 2), min_df=1, sublinear_tf=True)
    return {"char": char, "word": word, "char+word": FeatureUnion([("c", char), ("w", word)])}[kind]


def select_linear(train, val, target, classes, dry_run):
    """Choose features and C on VALIDATION only."""
    best = None
    for feat in ("char", "word", "char+word"):
        for C in (0.5, 2.0, 8.0):
            for cw in (None, "balanced"):
                vec = featurizer(feat)
                X = vec.fit_transform([text_of(r) for r in train])
                clf = LogisticRegression(max_iter=3000, C=C, class_weight=cw, random_state=0)
                clf.fit(X, [labels(r, dry_run)[target] for r in train])
                pv = clf.predict(vec.transform([text_of(r) for r in val]))
                f1 = f1_score([labels(r, dry_run)[target] for r in val], pv, labels=list(classes), average="macro", zero_division=0)
                if best is None or f1 > best[0]:
                    best = (f1, feat, C, cw, vec, clf)
    return best


def predict_proba_full(clf, vec, rows, classes):
    P = np.zeros((len(rows), len(classes)))
    raw = clf.predict_proba(vec.transform([text_of(r) for r in rows]))
    for j, c in enumerate(clf.classes_):
        P[:, classes.index(c)] = raw[:, j]
    return P


def case_rates(y: list[str], pred: list[str]) -> dict:
    """Warning view: a 'warning' is fraudulent or suspicious_needs_verification."""
    yw = np.array([v in FRAUD_LIKE for v in y])
    pw = np.array([v in FRAUD_LIKE for v in pred])
    legit = np.array([v == "legitimate" for v in y])
    fraud = np.array([v == "fraudulent" for v in y])
    return {"legitimate_false_warning_rate": round(float(pw[legit].mean()), 4) if legit.any() else None,
            "fraud_missed_rate": round(float((~pw[fraud]).mean()), 4) if fraud.any() else None,
            "warning_precision": round(float(yw[pw].mean()), 4) if pw.any() else None,
            "warning_recall": round(float(pw[yw].mean()), 4) if yw.any() else None}


def laya_call(url: str, token: str | None, r: dict) -> dict:
    body = json.dumps({"request_id": r["id"], "evidence": {"message": {k: r["message"].get(k) for k in ("from_address", "subject", "body")}}}).encode()
    req = urllib.request.Request(url.rstrip("/") + "/v1/shadow/infer", data=body, method="POST",
                                 headers={"content-type": "application/json", **({"authorization": f"Bearer {token}"} if token else {})})
    with urllib.request.urlopen(req, timeout=30) as resp:
        return json.loads(resp.read())


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pool", type=Path, required=True, help="train+validation pool (gold-labelled, or drafts with --dry-run)")
    ap.add_argument("--blind", type=Path, help="sealed blind test (final evaluation only)")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--laya-url")
    ap.add_argument("--laya-token")
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()

    pool = load(a.pool)
    assert_not_blind(pool, "model selection pool")
    if a.dry_run:
        # Pseudo splits held out by scenario family (deterministic), for pipeline checks only.
        fams = sorted({r["scenario_family"] for r in pool})
        val_fams = {f for f in fams if int(hashlib.sha256(f.encode()).hexdigest(), 16) % 4 == 0}
        for r in pool:
            r["split"] = "validation" if r["scenario_family"] in val_fams else "train"
        # Make the paired bank-change families straddle splits by language as well, so the dry run exercises every head.
        test = [r for r in pool if r["split"] == "validation" and r["language"] != "en"]
        val = [r for r in pool if r["split"] == "validation" and r["language"] == "en"]
        test_name = "PSEUDO-TEST (held-out families, non-English) - DRY RUN, NOT EVIDENCE"
    else:
        usable = [r for r in pool if r.get("gold") is not None and r["review_status"] != "rejected"]
        val = [r for r in usable if r["split"] == "validation"]
        if not a.blind:
            raise SystemExit("a real evaluation needs --blind; use --dry-run for pipeline checks")
        test = load_blind_for_final_evaluation(a.blind, "NFMD Gold v1 final evaluation", ["tfidf", "netra-bec-v0.1", "laya"])
        test_name = "BLIND TEST (sealed)"
        pool = usable
    train = [r for r in pool if r["split"] == "train"]
    report = {"mode": "DRY RUN - machine-suggested labels; NOT EVIDENCE" if a.dry_run else "gold labels",
              "test_set": test_name, "sizes": {"train": len(train), "validation": len(val), "test": len(test)},
              "test_languages": dict(Counter(r["language"] for r in test)), "heads": {}}

    # intent
    f1v, feat, C, cw, vec, clf = select_linear(train, val, "intent", INTENTS, a.dry_run)
    P = predict_proba_full(clf, vec, test, INTENTS)
    y = [labels(r, a.dry_run)["intent"] for r in test]
    report["heads"]["intent"] = {"selected_on_validation": {"features": feat, "C": C, "class_weight": cw, "val_macro_f1": round(float(f1v), 4)},
                                 **multiclass_report(y, [INTENTS[i] for i in P.argmax(1)], INTENTS, P, test)}

    # indicators (multi-label, one-vs-rest, char+word features)
    vec_i = featurizer("char+word")
    Xtr = vec_i.fit_transform([text_of(r) for r in train])
    Xte = vec_i.transform([text_of(r) for r in test])
    ind = {}
    for name in INDICATORS:
        ytr = [name in labels(r, a.dry_run)["indicators"] for r in train]
        yte = np.array([name in labels(r, a.dry_run)["indicators"] for r in test])
        if len(set(ytr)) < 2:
            ind[name] = {"status": "not trainable (one class in train)", "support_test": int(yte.sum())}
            continue
        m = LogisticRegression(max_iter=3000, class_weight="balanced", random_state=0).fit(Xtr, ytr)
        p = m.predict(Xte).astype(bool)
        tp = int((p & yte).sum())
        ind[name] = {"precision": round(tp / max(p.sum(), 1), 4), "recall": round(tp / max(yte.sum(), 1), 4), "support_test": int(yte.sum())}
    report["heads"]["indicators"] = ind

    # case assessment, text only (expected to be limited by design)
    f1v, feat, C, cw, vec, clf = select_linear(train, val, "case_assessment", CASE_ASSESSMENTS, a.dry_run)
    P = predict_proba_full(clf, vec, test, CASE_ASSESSMENTS)
    y = [labels(r, a.dry_run)["case_assessment"] for r in test]
    pred = [CASE_ASSESSMENTS[i] for i in P.argmax(1)]
    report["heads"]["case_assessment_text_only"] = {"note": "text alone cannot see vendor records; NETRA decides this in Rust with context",
                                                    **multiclass_report(y, pred, CASE_ASSESSMENTS, P, test), **case_rates(y, pred)}

    # legacy scenario-category systems (trained on synthetic v0.1)
    y = [labels(r, a.dry_run)["scenario_category"] for r in test]
    legacy = {}
    try:
        from netra_bec.dataset import load_all
        from netra_bec.modeling import label_ids
        data = load_all(Path("data/netra-fraud-v0.1"))
        v = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
        m = LogisticRegression(max_iter=2000, C=4.0, random_state=42).fit(v.fit_transform([r["text"] for r in data["train"]]), label_ids(data["train"]))
        from netra_bec.labels import ID2LABEL
        pred = [ID2LABEL[int(i)] for i in m.predict(v.transform([text_of(r) for r in test]))]
        legacy["tfidf_synthetic_v0.1"] = multiclass_report(y, pred, SCENARIO_CATEGORIES, None, test)
    except FileNotFoundError:
        legacy["tfidf_synthetic_v0.1"] = "synthetic v0.1 data not generated"
    onnx_dir = Path("artifacts/netra-bec-v0.1/onnx")
    if (onnx_dir / "model.onnx").exists():
        import onnxruntime as ort
        from tokenizers import Tokenizer
        tok = Tokenizer.from_file(str(onnx_dir / "tokenizer.json"))
        tok.enable_truncation(max_length=256)
        sess = ort.InferenceSession(str(onnx_dir / "model.onnx"), providers=["CPUExecutionProvider"])
        labs = json.loads((onnx_dir / "labels.json").read_text())
        pred, lat = [], []
        for r in test:
            s = time.perf_counter()
            ids = np.array([tok.encode(text_of(r)).ids], dtype=np.int64)
            pred.append(labs[int(sess.run(["logits"], {"input_ids": ids, "attention_mask": np.ones_like(ids)})[0][0].argmax())])
            lat.append((time.perf_counter() - s) * 1000)
        legacy["netra_bec_v0.1"] = {**multiclass_report(y, pred, SCENARIO_CATEGORIES, None, test),
                                    "latency_ms_p50": round(float(np.percentile(lat, 50)), 1)}
    report["heads"]["scenario_category_legacy"] = legacy

    if a.laya_url:
        y_int = [labels(r, a.dry_run)["intent"] for r in test]
        outs, lat = [], []
        for r in test:
            s = time.perf_counter()
            outs.append(laya_call(a.laya_url, a.laya_token, r))
            lat.append((time.perf_counter() - s) * 1000)
        pred = [o["answers"]["intent"]["choice"] for o in outs]
        report["heads"]["laya_shadow"] = {"schema_version": outs[0]["schema_version"], "model": outs[0]["model"],
                                          "intent": multiclass_report(y_int, pred, INTENTS, None, test),
                                          "latency_ms_p50": round(float(np.percentile(lat, 50)), 1)}

    a.out.mkdir(parents=True, exist_ok=True)
    (a.out / "gold_evaluation.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    summary = {h: (v.get("macro_f1") if isinstance(v, dict) else v) for h, v in report["heads"].items() if h != "indicators"}
    print(json.dumps({"mode": report["mode"], "sizes": report["sizes"], "macro_f1": summary}, indent=2, default=str))


if __name__ == "__main__":
    main()
