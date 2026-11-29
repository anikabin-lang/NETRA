"""Evaluate the MULTILINGUAL Laya checkpoint with the official Python reference
implementation (rl_agent_api.RLAgent), because @receptron/laya 0.2.0 cannot load
it (the Node package hard-codes BERT special tokens [CLS]/[SEP]/[MASK]/[PAD];
mmBERT uses <bos>/<eos>/<mask>/<pad>).

Writes the same JSONL schema as evaluate.mjs so score.py works unchanged.
answer_confidence is computed exactly as the Node package defines it: max(p)
(for noul: max(p, 1 - p)).

Usage (from ml/):
    .venv/bin/python laya-eval/evaluate_python_ref.py --model-dir .laya-cache/multilingual-model \
        --split test --out laya-eval/results/ml_test.jsonl
"""

from __future__ import annotations

import argparse
import json
import resource
import sys
import time
from pathlib import Path

import numpy as np
import torch

HERE = Path(__file__).resolve().parent


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--model-dir", type=Path, required=True)
    ap.add_argument("--split", default="test")
    ap.add_argument("--data", type=Path, default=Path("data/netra-fraud-v0.1"))
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--threads", type=int, default=4)
    a = ap.parse_args()

    torch.set_num_threads(a.threads)
    sys.path.insert(0, str(a.model_dir.resolve()))
    from rl_agent_api import RLAgent  # noqa: E402  (official reference implementation)
    from rl_common import build_sequence  # noqa: E402

    questions = json.loads((HERE / "questions.json").read_text())
    t0 = time.perf_counter()
    agent = RLAgent(str(a.model_dir), device="cpu")
    load_ms = round((time.perf_counter() - t0) * 1000)
    cfg, tok = agent.cfg, agent.tok

    rows = [json.loads(l) for l in (a.data / f"{a.split}.jsonl").read_text().splitlines() if l.strip()]
    out_lines, lat, truncated_records = [], [], 0
    for rec in rows:
        # Per-question truncation, measured with the reference sequence builder.
        state_tokens = len(tok(rec["text"], add_special_tokens=False)["input_ids"])
        cut = False
        for qdef in questions.values():
            q = RLAgent._to_internal(qdef)
            header = len(build_sequence(tok, "", q, cfg["max_len"], cfg["head_max_len"])[0]) - 1
            if state_tokens > cfg["max_len"] - header - 1:
                cut = True
        truncated_records += cut

        s = time.perf_counter()
        res = agent.system_one(rec["text"], questions)
        lat.append((time.perf_counter() - s) * 1000)
        ans = res["answers"]

        def conf(probs: dict) -> float:
            return round(max(probs.values()), 4)

        out_lines.append(json.dumps({
            "id": rec["id"], "label": rec["label"], "language": rec["language"], "channel": rec["channel"],
            "scenario_id": rec["scenario_id"], "input_tokens_all_questions": res["usage"]["input_tokens"],
            "evidence_truncated": cut, "latency_ms": round(lat[-1], 1),
            "scam_type": {"choice": ans["scam_type"]["choice"], "probabilities": ans["scam_type"]["probabilities"],
                          "answer_confidence": conf(ans["scam_type"]["probabilities"])},
            "suspiciousness": {"score": ans["suspiciousness"]["score"], "probabilities": ans["suspiciousness"]["probabilities"],
                               "answer_confidence": conf(ans["suspiciousness"]["probabilities"])},
            "needs_verification": {"noul": ans["needs_verification"]["noul"],
                                   "answer_confidence": round(max(ans["needs_verification"]["noul"], 1 - ans["needs_verification"]["noul"]), 4)},
            "ambiguous": {"noul": ans["ambiguous"]["noul"],
                          "answer_confidence": round(max(ans["ambiguous"]["noul"], 1 - ans["ambiguous"]["noul"]), 4)},
        }, ensure_ascii=False))

    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text("\n".join(out_lines) + "\n")
    meta = {
        "implementation": "official Python reference (rl_agent_api.RLAgent), PyTorch CPU",
        "model_repo": "convaiinnovations/laya", "model_revision": "246177e5cb70334c9831c0730864a93c836aac8f",
        "checkpoint": "multilingual/ (mmBERT-base encoder)", "max_len": cfg["max_len"], "head_max_len": cfg["head_max_len"],
        "temperatures": {"by_type": cfg.get("temperature"), "by_options": cfg.get("temperature_by_options")},
        "calibration_note": "multilingual checkpoint ships unfitted temperatures [1,1,1]; probabilities are uncalibrated",
        "torch": torch.__version__, "threads": a.threads, "split": a.split, "n": len(rows),
        "load_ms": load_ms, "peak_rss_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 2**20, 1),
        "latency_ms": {"p50": round(float(np.percentile(lat, 50)), 1), "p95": round(float(np.percentile(lat, 95)), 1)},
        "records_with_evidence_truncation": truncated_records,
    }
    a.out.with_suffix(".meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    print(json.dumps(meta, indent=2))


if __name__ == "__main__":
    main()
