"""Evaluate a trained NETRA-BEC 0.3 run. Thresholds come from validation; tests are scored once.

  python -m netra_bec.v3.evaluate --run artifacts/netra-bec-0.3-xlmr-shared [--full-heldout]

Evaluation sets are reported SEPARATELY and never pooled:
  public_meajor/   validation (thresholds), test_in_source, test_heldout_source_trec7 (source-held-out;
                   NOT a human-reviewed blind benchmark)
  synthetic/       test_generated_unseen_families (Claude-written templates, unseen families),
                   eval_calibration_drafts (Claude drafts; template-seen; proposed labels; optimistic)
"""

from __future__ import annotations

import argparse
import json
import random
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
from safetensors.torch import load_file

from netra_gold.metrics import choose_threshold, multiclass_report, multilabel_report, risk_report
from netra_gold.schema_v2 import INDICATORS, INTENTS

from ..modeling import pick_device
from .model import NetraBec, PHISHING_LABELS
from .train import predict, read

HELDOUT_SAMPLE = 8000


def load_run(run: Path, device):
    from transformers import AutoConfig, AutoModel, AutoTokenizer
    meta_path = run / "training_meta.json" if (run / "training_meta.json").exists() else run / "training_config.json"  # run dir or release bundle
    meta = json.loads(meta_path.read_text())
    tok = AutoTokenizer.from_pretrained(run)
    enc = AutoModel.from_config(AutoConfig.from_pretrained(run / "encoder_config"), add_pooling_layer=False)
    model = NetraBec(enc, enc.config.hidden_size, meta["config"]["heads"])
    model.load_state_dict(load_file(str(run / "model.safetensors")))
    return meta, tok, model.to(device).eval()


def phish_ex(rows, ml):
    return [{"text": r["text"], "phishing": PHISHING_LABELS.index(r["label"]), "max_len": ml} for r in rows]


def msg_ex(rows, ml):
    return [{"text": r["text"], "intent": INTENTS.index(r["intent"]), "indicators": [float(i in r["indicators"]) for i in INDICATORS],
             "max_len": ml} for r in rows]


def sample(rows, n, seed=7):
    if len(rows) <= n:
        return rows
    rng = random.Random(seed)
    by = defaultdict(list)
    for r in rows:
        by[r["label"]].append(r)
    out = []
    for lab, rs in sorted(by.items()):
        out += rng.sample(rs, round(n * len(rs) / len(rows)))
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--run", type=Path, required=True)
    ap.add_argument("--full-heldout", action="store_true")
    a = ap.parse_args()
    device = pick_device("auto")
    meta, tok, model = load_run(a.run, device)
    cfg = meta["config"]
    d = Path(cfg["data_dir"])
    rep = {"run": cfg["run_name"], "version": cfg["version"], "heads": cfg["heads"], "backbone": cfg["backbone"],
           "revision": cfg["revision"], "best_epoch": meta["best_epoch"], "train_wall_time_s": meta["wall_time_s"]}
    thresholds = {}
    if "phishing" in cfg["heads"]:
        y = lambda rs: np.array([r["label"] == "phishing" for r in rs])  # noqa: E731
        va = read(d / "phishing/validation.jsonl")
        sv = predict(model, tok, phish_ex(va, cfg["max_len_phishing"]), device)["phishing"][:, 1]
        th = choose_threshold(y(va), sv, max_legit_fpr=0.01)
        thresholds["phishing"] = th
        pub = {"validation": risk_report(y(va), sv, th["threshold"]), "threshold": th}
        held = read(d / "phishing/test_heldout_source.jsonl")
        sets = {"test_in_source": read(d / "phishing/test_in_source.jsonl"),
                "test_heldout_source_trec7": held if a.full_heldout else sample(held, HELDOUT_SAMPLE)}
        for name, rs in sets.items():
            t1 = time.time()
            s = predict(model, tok, phish_ex(rs, cfg["max_len_phishing"]), device)["phishing"][:, 1]
            secs = time.time() - t1
            pub[name] = risk_report(y(rs), s, th["threshold"], groups=np.array([r["group"] for r in rs])) | {
                "n_scored": len(rs), "of_total": len(held) if name.endswith("trec7") else len(rs),
                "report_at_threshold": multiclass_report(["phishing" if b else "benign" for b in y(rs)],
                                                         ["phishing" if q >= th["threshold"] else "benign" for q in s],
                                                         list(PHISHING_LABELS)),
                "throughput_records_per_s_mps_batch32": round(len(rs) / secs, 1)}
            if name == "test_in_source":
                pub[name]["per_source"] = {src: risk_report(y([r for r in rs if r["source"] == src]),
                                                            s[np.array([r["source"] == src for r in rs])], th["threshold"])
                                           for src in sorted({r["source"] for r in rs})}
            pub[name]["per_language"] = {lang: {"n": int(m.sum()), **{k: v for k, v in risk_report(y(rs)[m], s[m], th["threshold"]).items()
                                                                      if k in ("legit_fpr", "fraud_fnr", "auprc")}}
                                         for lang in sorted({r["language"] for r in rs})
                                         if (m := np.array([r["language"] == lang for r in rs])).sum() >= 30}
        rep["public_meajor"] = pub
    if "intent" in cfg["heads"]:
        va = read(d / "intent/validation.jsonl")
        Pv = predict(model, tok, msg_ex(va, cfg["max_len_message"]), device)["indicators"]
        th = {}
        for j, name in enumerate(INDICATORS):
            yv = np.array([name in r["indicators"] for r in va])
            if yv.any() and (~yv).any():
                c = np.linspace(0.1, 0.9, 17)
                f1 = [((Pv[:, j] >= t) & yv).sum() * 2 / max(1, (Pv[:, j] >= t).sum() + yv.sum()) for t in c]
                th[name] = float(c[int(np.argmax(f1))])
            else:
                th[name] = 0.5
        thresholds["indicators"] = th
        syn = {"indicator_thresholds": th, "note": "Synthetic (Claude-written) text and labels; not evidence of real-world performance"}
        for name, file in (("test_generated_unseen_families", "test_generated"), ("eval_calibration_drafts", "eval_calibration")):
            rs = read(d / f"intent/{file}.jsonl")
            p = predict(model, tok, msg_ex(rs, cfg["max_len_message"]), device)
            pi = [INTENTS[i] for i in p["intent"].argmax(1)]
            yi = [r["intent"] for r in rs]
            Y = [[i in r["indicators"] for i in INDICATORS] for r in rs]
            res = {"intent": multiclass_report(yi, pi, list(INTENTS), p["intent"]),
                   "indicators": multilabel_report(Y, p["indicators"], list(INDICATORS), th)}
            for key in ("language", "channel", "family"):
                res[f"intent_by_{key}"] = {v: {"n": len(ix), "accuracy": round(float(np.mean([yi[i] == pi[i] for i in ix])), 4)}
                                           for v in sorted({r[key] for r in rs}) if (ix := [i for i, r in enumerate(rs) if r[key] == v])}
            res["errors"] = [{"id": r["id"], "family": r["family"], "language": r["language"], "true_intent": yi[i], "pred_intent": pi[i],
                              "true_indicators": r["indicators"],
                              "pred_indicators": [INDICATORS[j] for j in range(len(INDICATORS)) if p["indicators"][i, j] >= th[INDICATORS[j]]]}
                             for i, r in enumerate(rs) if yi[i] != pi[i]][:40]
            syn[name] = res
        rep["synthetic"] = syn
    rep["thresholds"] = thresholds
    out = a.run / ("evaluation_full.json" if a.full_heldout else "evaluation.json")
    out.write_text(json.dumps(rep, indent=2) + "\n")
    (a.run / "thresholds.json").write_text(json.dumps(thresholds, indent=2) + "\n")
    summary = {"run": rep["run"]}
    if "public_meajor" in rep:
        for k in ("test_in_source", "test_heldout_source_trec7"):
            r = rep["public_meajor"][k]
            summary[k] = {"macro_f1": r["report_at_threshold"]["macro_f1"], "legit_fpr": r["legit_fpr"], "fraud_fnr": r["fraud_fnr"],
                          "auprc": r["auprc"], "ece": r["ece"], "n": r["n_scored"]}
    if "synthetic" in rep:
        for k in ("test_generated_unseen_families", "eval_calibration_drafts"):
            summary[k] = {"intent_macro_f1": rep["synthetic"][k]["intent"]["macro_f1"],
                          "indicator_micro_f1": rep["synthetic"][k]["indicators"]["micro_f1"]}
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
