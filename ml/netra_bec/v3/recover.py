"""Recover the interrupted NETRA-BEC 0.3 shared XLM-R checkpoint (killed by a memory guard after
epoch-1 validation, 2026-11-29 01:17). Diagnostic, VALIDATION-ONLY evaluation; no test set is read.

  python -m netra_bec.v3.recover --run artifacts/netra-bec-0.3-xlmr-shared

Writes recovery_meta.json and a training_meta.json explicitly marked `reconstructed`. Never
modifies model.safetensors (made read-only here).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import stat
import time
from pathlib import Path

import numpy as np

ML = Path(__file__).resolve().parents[2]


def sha256(p: Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for c in iter(lambda: f.read(1 << 20), b""):
            h.update(c)
    return h.hexdigest()


def atomic_json(p: Path, obj) -> None:
    tmp = p.with_suffix(p.suffix + ".tmp")
    tmp.write_text(json.dumps(obj, indent=2) + "\n")
    os.replace(tmp, p)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--run", type=Path, required=True)
    a = ap.parse_args()
    ck = a.run / "model.safetensors"
    os.chmod(ck, stat.S_IRUSR | stat.S_IRGRP | stat.S_IROTH)  # preserve: read-only
    cfg_path = ML / "configs/netra-bec-0.3-xlmr-shared.json"
    cfg = json.loads(cfg_path.read_text())
    log = [json.loads(l) for l in (a.run / "train_log.jsonl").read_text().splitlines() if l.strip()]
    from netra_gold.schema_v2 import INDICATORS, INTENTS
    from .model import PHISHING_LABELS
    if not (a.run / "training_meta.json").exists():
        atomic_json(a.run / "training_meta.json", {
            "model": "NETRA-BEC", "version": cfg["version"], "config": cfg, "best_epoch": 1, "history": [],
            "reconstructed": True,
            "reconstruction_basis": f"{cfg_path.relative_to(ML)} (last modified 01:00:08, run started 01:00:13) + train_log.jsonl; "
                                    "epoch-1 validation result was lost in the kill",
            "labels": {"phishing": list(PHISHING_LABELS), "intent": list(INTENTS), "indicators": list(INDICATORS)},
            "preprocessing": "netra-text-1"})
    from ..modeling import pick_device
    from .evaluate import load_run, msg_ex, phish_ex
    from .train import predict, read
    from netra_gold.metrics import multiclass_report, risk_report, choose_threshold, multilabel_report
    device = pick_device("auto")
    t0 = time.time()
    meta, tok, model = load_run(a.run, device)
    d = ML / cfg["data_dir"]
    va_p = read(d / "phishing/validation.jsonl")
    va_m = read(d / "intent/validation.jsonl")
    pp = predict(model, tok, phish_ex(va_p, cfg["max_len_phishing"]), device)
    pm = predict(model, tok, msg_ex(va_m, cfg["max_len_message"]), device)
    finite = all(np.isfinite(v).all() for v in (*pp.values(), *pm.values()))
    y = np.array([r["label"] == "phishing" for r in va_p])
    s = pp["phishing"][:, 1]
    th = choose_threshold(y, s, 0.01)
    yi = [r["intent"] for r in va_m]
    pi = [INTENTS[i] for i in pm["intent"].argmax(1)]
    rep = {"checkpoint": str(ck), "sha256": sha256(ck), "bytes": ck.stat().st_size,
           "status": "interrupted experimental checkpoint (epoch 1 of 2); unevaluated before recovery",
           "config_recovered": True, "evaluation_scope": "validation splits only (no test, no TREC-07)",
           "outputs_finite": bool(finite), "device": str(device), "seconds": round(time.time() - t0, 1),
           "phishing_validation_meajor": risk_report(y, s, th["threshold"]) | {"threshold": th,
               "at_0.5": multiclass_report(["phishing" if b else "benign" for b in y], ["phishing" if q >= .5 else "benign" for q in s], list(PHISHING_LABELS))},
           "intent_validation_synthetic_families": multiclass_report(yi, pi, list(INTENTS), pm["intent"]),
           "indicators_validation_synthetic_families": multilabel_report([[i in r["indicators"] for i in INDICATORS] for r in va_m],
                                                                          pm["indicators"], list(INDICATORS), {i: 0.5 for i in INDICATORS}),
           "last_logged_step": log[-1].get("step"), "steps_per_epoch": 481,
           "smoke": None}
    from .text import message_view
    smoke = model and predict(model, tok, [{"text": message_view("A", "a@b.example", None, "Bank change", "Please pay our new account today."),
                                            "intent": 0, "indicators": [0.0] * len(INDICATORS), "max_len": 192}], device)
    rep["smoke"] = {"intent": INTENTS[int(smoke["intent"].argmax())], "phishing_score": round(float(smoke["phishing"][0, 1]), 4)}
    atomic_json(a.run / "recovery_meta.json", rep)
    print(json.dumps({k: rep[k] for k in ("sha256", "outputs_finite", "seconds", "smoke")}, indent=1))
    pv = rep["phishing_validation_meajor"]
    print("phishing val: auprc", pv["auprc"], "fpr", pv.get("legit_fpr"), "fnr", pv.get("fraud_fnr"), "macroF1@0.5", pv["at_0.5"]["macro_f1"], "ece", pv["ece"])
    print("intent val macroF1", rep["intent_validation_synthetic_families"]["macro_f1"], "indicators micro", rep["indicators_validation_synthetic_families"]["micro_f1"])


if __name__ == "__main__":
    main()
