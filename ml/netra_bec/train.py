"""Fine-tune XLM-RoBERTa Base into NETRA-BEC (6-class sequence classifier).

Usage:
    python -m netra_bec.train --config configs/netra-bec-v0.1.json

Writes the best checkpoint (by validation macro-F1) to `output_dir/best`, a JSONL
training log, and `training_meta.json` (config, library versions, dataset hashes,
device, timings, memory). Checkpoints are large and git-ignored. Reports are small
and tracked.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import platform
import random
import time
from pathlib import Path

import torch
import transformers
from torch.optim import AdamW
from transformers import AutoModelForSequenceClassification, AutoTokenizer, get_linear_schedule_with_warmup

from .dataset import load_all
from .modeling import ID2LABEL, LABEL2ID, LABELS, label_ids, load_config, metrics, pick_device, predict_proba, set_seed


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def mps_memory_mb() -> dict:
    if not torch.backends.mps.is_available():
        return {}
    return {
        "current_allocated_mb": round(torch.mps.current_allocated_memory() / 2**20, 1),
        "driver_allocated_mb": round(torch.mps.driver_allocated_memory() / 2**20, 1),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", type=Path, required=True)
    parser.add_argument("--max-train-steps", type=int, default=0, help="stop early (smoke tests only)")
    args = parser.parse_args()
    cfg = load_config(args.config)

    set_seed(cfg["seed"])
    device = pick_device(cfg["device"])
    data_dir = Path(cfg["data_dir"])
    out_dir = Path(cfg["output_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    log_path = out_dir / "train_log.jsonl"
    log = log_path.open("w")

    def emit(event: dict) -> None:
        event["t"] = round(time.time() - t0, 1)
        log.write(json.dumps(event) + "\n")
        log.flush()
        print(json.dumps(event), flush=True)

    t0 = time.time()
    data = load_all(data_dir)
    train, val = data["train"], data["validation"]
    tokenizer = AutoTokenizer.from_pretrained(cfg["model_name"])
    model = AutoModelForSequenceClassification.from_pretrained(
        cfg["model_name"], num_labels=len(LABELS), id2label=ID2LABEL, label2id=LABEL2ID
    ).to(device)
    emit({"event": "loaded", "device": str(device), "train": len(train), "validation": len(val),
          "params_m": round(sum(p.numel() for p in model.parameters()) / 1e6, 1), **mps_memory_mb()})

    bs, accum = cfg["batch_size"], cfg["grad_accum_steps"]
    steps_per_epoch = math.ceil(len(train) / bs / accum)
    total_steps = steps_per_epoch * cfg["epochs"]
    no_decay = ("bias", "LayerNorm.weight", "layer_norm")
    groups = [
        {"params": [p for n, p in model.named_parameters() if not any(k in n for k in no_decay)], "weight_decay": cfg["weight_decay"]},
        {"params": [p for n, p in model.named_parameters() if any(k in n for k in no_decay)], "weight_decay": 0.0},
    ]
    optimizer = AdamW(groups, lr=cfg["learning_rate"])
    scheduler = get_linear_schedule_with_warmup(optimizer, int(total_steps * cfg["warmup_ratio"]), total_steps)

    rng = random.Random(cfg["seed"])
    best_f1, best_epoch, step = -1.0, 0, 0
    history = []
    for epoch in range(1, cfg["epochs"] + 1):
        model.train()
        order = train[:]
        rng.shuffle(order)
        running, seen = 0.0, 0
        for i in range(0, len(order), bs):
            batch = order[i : i + bs]
            enc = tokenizer([r["text"] for r in batch], truncation=True, max_length=cfg["max_length"],
                            padding=True, return_tensors="pt").to(device)
            labels = torch.tensor(label_ids(batch), device=device)
            loss = model(**enc, labels=labels).loss / accum
            loss.backward()
            running += loss.item() * accum
            seen += 1
            if seen % accum == 0:
                torch.nn.utils.clip_grad_norm_(model.parameters(), cfg["max_grad_norm"])
                optimizer.step()
                scheduler.step()
                optimizer.zero_grad(set_to_none=True)
                step += 1
                if step % cfg["log_every_steps"] == 0:
                    emit({"event": "step", "epoch": epoch, "step": step, "of": total_steps,
                          "loss": round(running / seen, 4), "lr": scheduler.get_last_lr()[0], **mps_memory_mb()})
                if args.max_train_steps and step >= args.max_train_steps:
                    break
        probs = predict_proba(model, tokenizer, [r["text"] for r in val], device, cfg["max_length"])
        val_metrics = metrics(label_ids(val), probs.argmax(1).tolist())
        history.append({"epoch": epoch, "train_loss": round(running / max(seen, 1), 4),
                        "val_macro_f1": val_metrics["macro_f1"], "val_accuracy": val_metrics["accuracy"]})
        emit({"event": "epoch", **history[-1], **mps_memory_mb()})
        if val_metrics["macro_f1"] > best_f1:
            best_f1, best_epoch = val_metrics["macro_f1"], epoch
            model.save_pretrained(out_dir / "best")
            tokenizer.save_pretrained(out_dir / "best")
            emit({"event": "checkpoint", "epoch": epoch, "val_macro_f1": best_f1})
        if args.max_train_steps and step >= args.max_train_steps:
            break

    meta = {
        "run_name": cfg["run_name"],
        "config": cfg,
        "best_epoch": best_epoch,
        "best_val_macro_f1": best_f1,
        "history": history,
        "device": str(device),
        "wall_time_s": round(time.time() - t0, 1),
        "versions": {"python": platform.python_version(), "torch": torch.__version__, "transformers": transformers.__version__},
        "machine": {"platform": platform.platform(), "processor": platform.processor()},
        "dataset": {
            "dir": str(data_dir),
            "manifest": json.loads((data_dir / "manifest.json").read_text()),
            "sha256": {p.name: sha256_file(p) for p in sorted(data_dir.glob("*.jsonl"))},
        },
        "max_train_steps": args.max_train_steps or None,
    }
    (out_dir / "training_meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    report_dir = Path(cfg["report_dir"])
    report_dir.mkdir(parents=True, exist_ok=True)
    if not args.max_train_steps:
        (report_dir / "training_meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    emit({"event": "done", "best_epoch": best_epoch, "best_val_macro_f1": best_f1})
    log.close()


if __name__ == "__main__":
    main()
