"""Evaluate a vision-language model (optionally with a LoRA adapter) on the
NETRA-Vision test split: JSON validity and per-field exact match.

Usage: python evaluate_vision.py --model mlx-community/Qwen3.5-2B-4bit --data data/netra-vision-v0.1 \
           [--adapter adapters/netra-vision-v0.1] --out reports/base.json
"""

from __future__ import annotations

import argparse
import json
import re
import time
from pathlib import Path

import mlx.core as mx
from mlx_vlm import generate, load
from mlx_vlm.prompt_utils import apply_chat_template

FIELDS = ("document_type", "bank_account", "ifsc", "requests_bank_change")


def parse(text: str) -> dict | None:
    match = re.search(r"\{.*\}", text, re.S)
    if not match:
        return None
    try:
        value = json.loads(match.group(0))
    except json.JSONDecodeError:
        return None
    return value if isinstance(value, dict) else None


def norm(v):
    return str(v).strip().lower() if v is not None else "null"


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("--model", required=True)
    p.add_argument("--data", type=Path, required=True)
    p.add_argument("--adapter")
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--max-tokens", type=int, default=120)
    a = p.parse_args()

    model, processor = load(a.model, adapter_path=a.adapter)
    rows = [json.loads(l) for l in (a.data / "test.jsonl").read_text().splitlines()]
    correct = {f: 0 for f in FIELDS}
    valid, all_fields, outputs, t0 = 0, 0, [], time.time()
    for row in rows:
        prompt = apply_chat_template(processor, model.config, row["messages"][0]["content"], num_images=1)
        result = generate(model, processor, prompt, image=[str(a.data / row["images"][0])],
                          max_tokens=a.max_tokens, temperature=0.0, verbose=False)
        text = getattr(result, "text", result)
        gold = json.loads(row["messages"][1]["content"])
        pred = parse(text)
        ok_all = pred is not None
        if pred is not None:
            valid += 1
            for f in FIELDS:
                hit = norm(pred.get(f)) == norm(gold[f])
                correct[f] += hit
                ok_all &= hit
        all_fields += ok_all
        outputs.append({"image": row["images"][0], "gold": gold, "raw": text[:400]})
    n = len(rows)
    report = {
        "model": a.model, "adapter": a.adapter, "n": n,
        "json_valid_rate": round(valid / n, 3),
        "field_exact_match": {f: round(c / n, 3) for f, c in correct.items()},
        "all_fields_correct_rate": round(all_fields / n, 3),
        "seconds": round(time.time() - t0, 1),
        "peak_memory_gb": round(mx.get_peak_memory() / 2**30, 2),
        "outputs": outputs,
    }
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({k: v for k, v in report.items() if k != "outputs"}, indent=2))


if __name__ == "__main__":
    main()
