"""Fine-tune NETRA-BEC 0.3 (shared multi-task or separate heads) on M2/MPS.

  python -m netra_bec.v3.train --config configs/netra-bec-0.3-xlmr-shared.json

Masked multi-task loss: every example carries labels for ONE task family (MeAJOR: phishing;
NETRA drafts/generated: intent + indicators). Losses are computed only where labels exist;
no label is fabricated to make a record fit every task.
Model selection (best epoch) uses validation only. Test sets are never read here.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import subprocess
import resource
import time
from pathlib import Path

import numpy as np
import torch
from safetensors.torch import save_file
from sklearn.metrics import f1_score
from torch import nn

from netra_gold.schema_v2 import INDICATORS, INTENTS

from ..modeling import pick_device, set_seed
from .model import NetraBec, PHISHING_LABELS
from .text import PREPROCESSING_VERSION


def read(p: Path) -> list[dict]:
    return [json.loads(l) for l in p.read_text(encoding="utf-8").split("\n") if l.strip()]


def stratified_sample(rows: list[dict], n: int | None, seed: int) -> list[dict]:
    if not n or n >= len(rows):
        return rows
    rng = random.Random(seed)
    by = {}
    for r in rows:
        by.setdefault(r["label"], []).append(r)
    out = []
    for lab, rs in sorted(by.items()):
        rng.shuffle(rs)
        out += rs[: round(n * len(rs) / len(rows))]
    rng.shuffle(out)
    return out


def examples(cfg: dict, split: str) -> list[dict]:
    d = Path(cfg["data_dir"])
    ex = []
    tasks = cfg.get("train_tasks", cfg["heads"])  # e.g. retrain only intent/indicator heads on a frozen encoder
    if "phishing" in cfg["heads"] and "phishing" in tasks:
        rows = read(d / "phishing" / f"{split}.jsonl")
        rows = stratified_sample(rows, cfg.get(f"phishing_{split}_limit"), cfg["seed"])
        ex += [{"text": r["text"], "phishing": PHISHING_LABELS.index(r["label"]), "max_len": cfg["max_len_phishing"]} for r in rows]
    if ("intent" in cfg["heads"] or "indicators" in cfg["heads"]) and ({"intent", "indicators"} & set(tasks)):
        rows = read(d / "intent" / f"{split}.jsonl")
        rep = cfg.get("intent_repeat", 1) if split == "train" else 1
        for _ in range(rep):
            ex += [{"text": r["text"], "intent": INTENTS.index(r["intent"]),
                    "indicators": [float(i in r["indicators"]) for i in INDICATORS], "max_len": cfg["max_len_message"]} for r in rows]
    return ex


FIXED_PADDING = False  # set from config: pad to max_len so MPS sees constant shapes and reuses buffers


def collate(tok, batch, device):
    ml = max(e["max_len"] for e in batch)
    enc = tok([e["text"] for e in batch], truncation=True, max_length=ml,
              padding="max_length" if FIXED_PADDING else True, return_tensors="pt")
    t = {k: v.to(device) for k, v in enc.items() if k in ("input_ids", "attention_mask")}
    lab = {}
    for key in ("phishing", "intent"):
        mask = [key in e for e in batch]
        lab[key] = (torch.tensor(mask, device=device), torch.tensor([e.get(key, 0) for e in batch], device=device))
    mask = [("indicators" in e) for e in batch]
    lab["indicators"] = (torch.tensor(mask, device=device),
                         torch.tensor([e.get("indicators", [0.0] * len(INDICATORS)) for e in batch], device=device))
    return t, lab


def loss_fn(out, lab, cfg, pos_weight):
    total = 0.0
    parts = {}
    for key in ("phishing", "intent"):
        if key in out:
            m, y = lab[key]
            if m.any():
                parts[key] = nn.functional.cross_entropy(out[key][m], y[m])
                total = total + cfg["loss_weights"].get(key, 1.0) * parts[key]
    if "indicators" in out:
        m, y = lab["indicators"]
        if m.any():
            parts["indicators"] = nn.functional.binary_cross_entropy_with_logits(out["indicators"][m], y[m], pos_weight=pos_weight)
            total = total + cfg["loss_weights"].get("indicators", 1.0) * parts["indicators"]
    return total, {k: float(v.detach()) for k, v in parts.items()}


@torch.no_grad()
def predict(model, tok, ex, device, bs=32):
    model.eval()
    outs = {k: [] for k in model.head_names}
    order = sorted(range(len(ex)), key=lambda i: len(ex[i]["text"]))
    for s in range(0, len(ex), bs):
        b = [ex[i] for i in order[s:s + bs]]
        t, _ = collate(tok, b, device)
        o = model(**t)
        for k, v in o.items():
            outs[k].append((v.softmax(-1) if k != "indicators" else v.sigmoid()).float().cpu().numpy())
    inv = np.argsort(order)
    return {k: np.concatenate(v)[inv] for k, v in outs.items()}


def validate(model, tok, val, device) -> dict:
    p = predict(model, tok, val, device)
    res = {}
    if "phishing" in p and any("phishing" in e for e in val):
        idx = [i for i, e in enumerate(val) if "phishing" in e]
        y = [val[i]["phishing"] for i in idx]
        res["phishing_macro_f1"] = float(f1_score(y, p["phishing"][idx].argmax(1), average="macro"))
    if "intent" in p and any("intent" in e for e in val):
        idx = [i for i, e in enumerate(val) if "intent" in e]
        y = [val[i]["intent"] for i in idx]
        res["intent_macro_f1"] = float(f1_score(y, p["intent"][idx].argmax(1), average="macro", labels=sorted(set(y))))
    if "indicators" in p and any("indicators" in e for e in val):
        idx = [i for i, e in enumerate(val) if "indicators" in e]
        Y = np.array([val[i]["indicators"] for i in idx], int)
        res["indicator_micro_f1"] = float(f1_score(Y, (p["indicators"][idx] >= 0.5).astype(int), average="micro", zero_division=0))
    res["selection_score"] = float(np.mean(list(res.values())))
    return res


def mem(device) -> dict:
    out = {"rss_peak_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 2 ** 20, 1)}
    if device.type == "mps":
        out["mps_allocated_mb"] = round(torch.mps.current_allocated_memory() / 2 ** 20, 1)
        out["mps_driver_mb"] = round(torch.mps.driver_allocated_memory() / 2 ** 20, 1)
    return out


def free_memory_pct() -> int | None:
    """macOS kernel memory level (% of memory available); None when unavailable."""
    try:
        return int(subprocess.run(["sysctl", "-n", "kern.memorystatus_level"], capture_output=True, text=True, timeout=5).stdout.strip())
    except Exception:
        return None


def atomic_json(p: Path, obj) -> None:
    tmp = p.with_suffix(p.suffix + ".tmp")
    tmp.write_text(json.dumps(obj, indent=2) + "\n")
    os.replace(tmp, p)


def save_weights(model, out_dir: Path, name: str = "model.safetensors") -> None:
    tmp = out_dir / (name + ".tmp")
    save_file({k: t.contiguous().cpu() for k, t in model.state_dict().items()}, str(tmp))
    os.replace(tmp, out_dir / name)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", type=Path, required=True)
    ap.add_argument("--max-steps", type=int, help="throughput probe: stop after N optimiser steps, no checkpoint")
    a = ap.parse_args()
    cfg = json.loads(a.config.read_text())
    set_seed(cfg["seed"])
    device = pick_device(cfg.get("device", "auto"))
    from transformers import AutoModel, AutoTokenizer, get_linear_schedule_with_warmup
    tok = AutoTokenizer.from_pretrained(cfg["backbone"], revision=cfg["revision"])
    enc = AutoModel.from_pretrained(cfg["backbone"], revision=cfg["revision"], add_pooling_layer=False)
    model = NetraBec(enc, enc.config.hidden_size, cfg["heads"])
    if cfg.get("init_from"):
        from safetensors.torch import load_file
        missing, unexpected = model.load_state_dict(load_file(cfg["init_from"]), strict=False)
        if missing or unexpected:
            raise SystemExit(f"init_from mismatch: missing={missing[:3]} unexpected={unexpected[:3]}")
    model = model.to(device)
    global FIXED_PADDING
    FIXED_PADDING = bool(cfg.get("fixed_padding"))
    if cfg.get("encoder_frozen"):
        for p_ in model.encoder.parameters():
            p_.requires_grad = False
    train, val = examples(cfg, "train"), examples(cfg, "validation")
    Yi = np.array([e["indicators"] for e in train if "indicators" in e]) if any("indicators" in e for e in train) else None
    pos_weight = (torch.tensor(np.clip((len(Yi) - Yi.sum(0)) / np.maximum(Yi.sum(0), 1), 1, 10), dtype=torch.float32, device=device)
                  if Yi is not None else None)
    head_params = [p for n, p in model.named_parameters() if n.startswith("heads.")]
    enc_params = [p for n, p in model.named_parameters() if not n.startswith("heads.") and p.requires_grad]
    opt = torch.optim.AdamW([{"params": enc_params, "lr": cfg["lr_encoder"]}, {"params": head_params, "lr": cfg["lr_heads"]}],
                            weight_decay=cfg["weight_decay"])
    bs, acc = cfg["batch_size"], cfg["grad_accum"]
    steps_per_epoch = (len(train) + bs * acc - 1) // (bs * acc)
    total_steps = a.max_steps or steps_per_epoch * cfg["epochs"]
    sched = get_linear_schedule_with_warmup(opt, int(cfg["warmup_ratio"] * total_steps), total_steps)
    out_dir = Path(cfg["output_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    log = (out_dir / "train_log.jsonl").open("a")
    rng = random.Random(cfg["seed"])
    best, history, step, t0 = -1.0, [], 0, time.time()
    min_free = cfg.get("min_free_memory_pct", 20)
    meta = {"model": "NETRA-BEC", "version": cfg["version"], "config": cfg, "status": "running", "best_epoch": None, "history": history,
            "global_step": 0, "started_at": time.strftime("%Y-%m-%dT%H:%M:%S"), "device": str(device), "preprocessing": PREPROCESSING_VERSION,
            "labels": {"phishing": list(PHISHING_LABELS), "intent": list(INTENTS), "indicators": list(INDICATORS)},
            "versions": {"torch": torch.__version__, "transformers": __import__("transformers").__version__},
            "memory_policy": {"fixed_padding": FIXED_PADDING, "min_free_memory_pct": min_free,
                              "mps_high_watermark": os.environ.get("PYTORCH_MPS_HIGH_WATERMARK_RATIO")}}
    atomic_json(out_dir / "training_meta.json", meta)
    print(json.dumps({"train_examples": len(train), "val_examples": len(val), "steps_per_epoch": steps_per_epoch, "device": str(device)}), flush=True)
    for epoch in range(1, cfg["epochs"] + 1):
        model.train()
        if cfg.get("encoder_frozen"):
            model.encoder.eval()  # frozen encoder: no dropout (also required by MPS SDPA without grad)
        order = list(range(len(train)))
        rng.shuffle(order)
        for b_start in range(0, len(order), bs):
            batch = [train[i] for i in order[b_start:b_start + bs]]
            t, lab = collate(tok, batch, device)
            loss, parts = loss_fn(model(**t), lab, cfg, pos_weight)
            if not torch.is_tensor(loss):
                continue
            (loss / acc).backward()
            if (b_start // bs + 1) % acc == 0:
                nn.utils.clip_grad_norm_(model.parameters(), cfg["max_grad_norm"])
                opt.step()
                sched.step()
                opt.zero_grad()
                step += 1
                if device.type == "mps" and step % 50 == 0:
                    torch.mps.empty_cache()
                if step % cfg.get("checkpoint_every", 200) == 0:
                    save_weights(model, out_dir, "last_step.safetensors")
                    meta.update(global_step=step, last_step_checkpoint=step)
                    atomic_json(out_dir / "training_meta.json", meta)
                free = free_memory_pct()
                if free is not None and free < min_free:
                    save_weights(model, out_dir, "last_step.safetensors")
                    meta.update(status="stopped_memory_guard", global_step=step, free_memory_pct=free, **mem(device))
                    atomic_json(out_dir / "training_meta.json", meta)
                    print(json.dumps({"stopped": "memory guard", "free_pct": free}), flush=True)
                    return
                if step % cfg["log_every"] == 0:
                    rec = {"epoch": epoch, "step": step, "loss": round(float(loss), 4), **parts, "free_memory_pct": free,
                           "examples_per_s": round(step * bs * acc / (time.time() - t0), 2), **mem(device)}
                    log.write(json.dumps(rec) + "\n")
                    log.flush()
                    os.fsync(log.fileno())
                    print(json.dumps(rec), flush=True)
                if a.max_steps and step >= a.max_steps:
                    print(json.dumps({"probe_seconds": round(time.time() - t0, 1), "examples_per_s": round(step * bs * acc / (time.time() - t0), 2),
                                      "free_memory_pct": free_memory_pct(), **mem(device)}))
                    return
        v = validate(model, tok, val, device)
        v.update({"epoch": epoch, "seconds": round(time.time() - t0, 1), **mem(device)})
        history.append(v)
        print(json.dumps({"validation": v}), flush=True)
        log.write(json.dumps({"validation": v}) + "\n")
        log.flush()
        os.fsync(log.fileno())
        if v["selection_score"] > best:
            best = v["selection_score"]
            save_weights(model, out_dir)
            tok.save_pretrained(out_dir)
            enc.config.save_pretrained(out_dir / "encoder_config")
            meta["best_epoch"] = epoch
        if cfg.get("save_optimizer", True):
            tmp = out_dir / "optimizer_scheduler.pt.tmp"
            torch.save({"optimizer": opt.state_dict(), "scheduler": sched.state_dict(), "epoch": epoch, "global_step": step}, tmp)
            os.replace(tmp, out_dir / "optimizer_scheduler.pt")
        meta.update(global_step=step, epochs_completed=epoch, wall_time_s=round(time.time() - t0, 1))
        atomic_json(out_dir / "training_meta.json", meta)
    meta.update(status="completed", best_epoch=max(history, key=lambda h: h["selection_score"])["epoch"], wall_time_s=round(time.time() - t0, 1))
    atomic_json(out_dir / "training_meta.json", meta)
    print(json.dumps({"done": True, "best_epoch": meta["best_epoch"], "wall_time_s": meta["wall_time_s"]}))


if __name__ == "__main__":
    main()
