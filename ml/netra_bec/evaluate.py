"""Evaluate NETRA-BEC against baselines on the held-out test split.

Usage:
    python -m netra_bec.evaluate --config configs/netra-bec-v0.1.json

Compares:
  1. fine-tuned NETRA-BEC (best checkpoint);
  2. pretrained XLM-RoBERTa Base with an untrained (randomly initialised) head,
     i.e. the same model before fine-tuning;
  3. a classical baseline: TF-IDF character n-grams + logistic regression trained
     on the same training split;
  4. a majority-class baseline.

Writes reports/<run>/evaluation.json, evaluation.md and predictions_test.jsonl.
All numbers come from this script's actual run. Synthetic test data does not
reflect real-world fraud prevalence or difficulty.
"""

from __future__ import annotations

import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np
import torch
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.linear_model import LogisticRegression
from transformers import AutoModelForSequenceClassification, AutoTokenizer

from .dataset import load_all
from .modeling import ID2LABEL, LABEL2ID, LABELS, label_ids, load_config, metrics, pick_device, predict_proba, set_seed

LEGIT = LABEL2ID["legitimate_business"]


def ece(probs: np.ndarray, y: list[int], bins: int = 10) -> float:
    conf = probs.max(1)
    correct = probs.argmax(1) == np.array(y)
    total = 0.0
    for lo in np.linspace(0, 1, bins, endpoint=False):
        mask = (conf > lo) & (conf <= lo + 1 / bins)
        if mask.any():
            total += mask.mean() * abs(correct[mask].mean() - conf[mask].mean())
    return round(float(total), 4)


def slices(records: list[dict], y: list[int], pred: list[int], key: str) -> dict:
    groups: dict[str, list[int]] = defaultdict(list)
    for i, r in enumerate(records):
        groups[r[key]].append(i)
    return {
        g: {"n": len(idx), "accuracy": round(float(np.mean([y[i] == pred[i] for i in idx])), 4),
            "macro_f1": metrics([y[i] for i in idx], [pred[i] for i in idx])["macro_f1"]}
        for g, idx in sorted(groups.items())
    }


def error_analysis(records: list[dict], y: list[int], probs: np.ndarray) -> dict:
    pred = probs.argmax(1)
    false_alarms, misses, confusions = [], [], Counter()
    for i, r in enumerate(records):
        if pred[i] == y[i]:
            continue
        row = {"id": r["id"], "scenario_id": r["scenario_id"], "true": ID2LABEL[y[i]], "pred": ID2LABEL[int(pred[i])],
               "confidence": round(float(probs[i].max()), 3), "text": r["text"][:220].replace("\n", " ")}
        if y[i] == LEGIT:
            false_alarms.append(row)
        elif pred[i] == LEGIT:
            misses.append(row)
        else:
            confusions[(ID2LABEL[y[i]], ID2LABEL[int(pred[i])])] += 1
    binary_fp = sum(1 for i in range(len(y)) if y[i] == LEGIT and pred[i] != LEGIT)
    binary_fn = sum(1 for i in range(len(y)) if y[i] != LEGIT and pred[i] == LEGIT)
    n_legit = sum(1 for v in y if v == LEGIT)
    return {
        "binary_fraud_vs_legit": {
            "false_positive_rate": round(binary_fp / max(n_legit, 1), 4),
            "false_negative_rate": round(binary_fn / max(len(y) - n_legit, 1), 4),
            "false_positives": binary_fp,
            "false_negatives": binary_fn,
        },
        "false_alarms_legit_flagged": sorted(false_alarms, key=lambda r: -r["confidence"])[:15],
        "missed_fraud_called_legit": sorted(misses, key=lambda r: -r["confidence"])[:15],
        "fraud_class_confusions": [{"true": t, "pred": p, "count": c} for (t, p), c in confusions.most_common()],
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--model-dir", type=Path)
    args = parser.parse_args()
    cfg = load_config(args.config)
    set_seed(cfg["seed"])
    device = pick_device(cfg["device"])
    data = load_all(Path(cfg["data_dir"]))
    train, test = data["train"], data["test"]
    y_test = label_ids(test)
    texts = [r["text"] for r in test]
    model_dir = args.model_dir or Path(cfg["output_dir"]) / "best"

    results = {}

    # 1. Fine-tuned NETRA-BEC
    tok = AutoTokenizer.from_pretrained(model_dir)
    model = AutoModelForSequenceClassification.from_pretrained(model_dir).to(device)
    probs = predict_proba(model, tok, texts, device, cfg["max_length"])
    pred = probs.argmax(1).tolist()
    results["netra_bec_finetuned"] = {
        **metrics(y_test, pred),
        "ece": ece(probs, y_test),
        "by_language": slices(test, y_test, pred, "language"),
        "by_channel": slices(test, y_test, pred, "channel"),
        "errors": error_analysis(test, y_test, probs),
    }
    del model
    if device.type == "mps":
        torch.mps.empty_cache()

    # 2. Pretrained model, untrained head (the model before fine-tuning)
    set_seed(cfg["seed"])
    base_tok = AutoTokenizer.from_pretrained(cfg["model_name"])
    base = AutoModelForSequenceClassification.from_pretrained(
        cfg["model_name"], num_labels=len(LABELS), id2label=ID2LABEL, label2id=LABEL2ID
    ).to(device)
    base_probs = predict_proba(base, base_tok, texts, device, cfg["max_length"])
    results["pretrained_untrained_head"] = metrics(y_test, base_probs.argmax(1).tolist())
    del base
    if device.type == "mps":
        torch.mps.empty_cache()

    # 3. TF-IDF + logistic regression
    vec = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
    x_train = vec.fit_transform([r["text"] for r in train])
    clf = LogisticRegression(max_iter=2000, C=4.0, random_state=cfg["seed"])
    clf.fit(x_train, label_ids(train))
    tfidf_probs = clf.predict_proba(vec.transform(texts))
    results["tfidf_logreg"] = {**metrics(y_test, tfidf_probs.argmax(1).tolist()),
                               "errors": {"binary_fraud_vs_legit": error_analysis(test, y_test, tfidf_probs)["binary_fraud_vs_legit"]}}

    # 4. Majority class
    majority = Counter(label_ids(train)).most_common(1)[0][0]
    results["majority_class"] = metrics(y_test, [majority] * len(y_test))

    report_dir = Path(cfg["report_dir"])
    report_dir.mkdir(parents=True, exist_ok=True)
    meta_path = Path(cfg["output_dir"]) / "training_meta.json"
    summary = {
        "run_name": cfg["run_name"],
        "test_split": {"n": len(test), "scenarios": sorted({r["scenario_id"] for r in test})},
        "model_dir": str(model_dir),
        "training": json.loads(meta_path.read_text()) if meta_path.exists() else None,
        "results": results,
        "caveats": [
            "Synthetic, template-generated data (v0.1); test families are held out but written by the same authors.",
            "Scores do not estimate real-world accuracy or fraud prevalence.",
            "Model confidence is not a probability of fraud.",
            "Not production-ready; evaluate on reviewed real-world-like data before relying on it.",
        ],
    }
    (report_dir / "evaluation.json").write_text(json.dumps(summary, indent=2, ensure_ascii=False) + "\n")
    with (report_dir / "predictions_test.jsonl").open("w", encoding="utf-8") as fh:
        for r, p in zip(test, probs):
            fh.write(json.dumps({"id": r["id"], "label": r["label"], "pred": ID2LABEL[int(p.argmax())],
                                 "probs": {ID2LABEL[i]: round(float(v), 4) for i, v in enumerate(p)}}) + "\n")
    (report_dir / "evaluation.md").write_text(render_md(summary))
    print(json.dumps({k: {"macro_f1": v["macro_f1"], "accuracy": v["accuracy"]} for k, v in results.items()}, indent=2))


def render_md(s: dict) -> str:
    r = s["results"]
    ft = r["netra_bec_finetuned"]
    lines = [
        f"# NETRA-BEC evaluation: {s['run_name']}",
        "",
        "Generated by `python -m netra_bec.evaluate`. **Synthetic data. Not an estimate of real-world performance.**",
        "",
        f"Test split: {s['test_split']['n']} records from held-out scenario families {', '.join(s['test_split']['scenarios'])}.",
        "",
        "## Model comparison (test split)",
        "",
        "| Model | Accuracy | Macro-F1 |",
        "|---|---|---|",
    ]
    for name, label in [("netra_bec_finetuned", "NETRA-BEC (fine-tuned XLM-R Base)"),
                        ("pretrained_untrained_head", "XLM-R Base, untrained head (before fine-tuning)"),
                        ("tfidf_logreg", "TF-IDF char n-grams + logistic regression"),
                        ("majority_class", "Majority class")]:
        lines.append(f"| {label} | {r[name]['accuracy']} | {r[name]['macro_f1']} |")
    lines += ["", "## NETRA-BEC per class", "", "| Class | Precision | Recall | F1 | Support |", "|---|---|---|---|---|"]
    for c, m in ft["per_class"].items():
        lines.append(f"| {c} | {m['precision']} | {m['recall']} | {m['f1-score']} | {int(m['support'])} |")
    cm = ft["confusion_matrix"]
    short = ["legit", "sup_imp", "pay_redir", "inv_fraud", "exec_imp", "phish"]
    lines += ["", "## Confusion matrix (rows = true, columns = predicted)", "", "| | " + " | ".join(short) + " |",
              "|---" * (len(short) + 1) + "|"]
    for name, row in zip(short, cm["rows_true_cols_pred"]):
        lines.append(f"| {name} | " + " | ".join(str(v) for v in row) + " |")
    b = ft["errors"]["binary_fraud_vs_legit"]
    lines += ["", "## Fraud vs legitimate", "",
              f"- False positives (legitimate flagged as fraud): {b['false_positives']} (rate {b['false_positive_rate']})",
              f"- False negatives (fraud called legitimate): {b['false_negatives']} (rate {b['false_negative_rate']})",
              f"- Expected calibration error (ECE): {ft['ece']}", "",
              "## Slices", "", "| Slice | n | Accuracy | Macro-F1 |", "|---|---|---|---|"]
    for key in ("by_language", "by_channel"):
        for g, m in ft[key].items():
            lines.append(f"| {key[3:]}={g} | {m['n']} | {m['accuracy']} | {m['macro_f1']} |")
    lines += ["", "## False alarms (legitimate → fraud), highest confidence first", ""]
    for e in ft["errors"]["false_alarms_legit_flagged"] or [{"text": "none"}]:
        lines.append(f"- {e.get('id', '')} → {e.get('pred', '')} ({e.get('confidence', '')}): {e['text'][:160]}")
    lines += ["", "## Missed fraud (fraud → legitimate)", ""]
    for e in ft["errors"]["missed_fraud_called_legit"] or [{"text": "none"}]:
        lines.append(f"- {e.get('id', '')} [{e.get('true', '')}] ({e.get('confidence', '')}): {e['text'][:160]}")
    lines += ["", "## Fraud-class confusions", ""]
    for e in ft["errors"]["fraud_class_confusions"] or [{"true": "none", "pred": "", "count": 0}]:
        lines.append(f"- {e['true']} → {e['pred']}: {e['count']}")
    lines += ["", "## Caveats", ""] + [f"- {c}" for c in s["caveats"]] + [""]
    return "\n".join(lines)


if __name__ == "__main__":
    main()
