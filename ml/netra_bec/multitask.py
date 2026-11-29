"""NETRA-BEC v2: shared encoder with an intent head (softmax over taxonomy v2 intents)
and an indicator head (independent sigmoids over v2 indicators). Context anomalies and
case assessment are NOT trained here: they are decided by deterministic business
checks + humans (D-036).

Prepared for the next phase; NOT yet trained on real data, because no human gold exists.

  python -m netra_bec.multitask --config configs/netra-bec-v2-multitask-xlmr.json
  python -m netra_bec.multitask --config ... --smoke        # tiny random encoder, 2 steps, no download

Data rules (enforced):
- only `taxonomy_version = v2` records; tiers `human_train` (+ `synthetic_dev` if the
  config sets synthetic_dev_weight > 0) for training, `validation` for model selection;
- `locked_test` records and anything under gold/blind/ are refused outright;
- training targets come from `gold` only. `proposed_labels` are accepted ONLY with
  --smoke, and smoke outputs are written to a directory marked NOT_EVIDENCE.
`heads` = ["intent", "indicators"] (multi-task) or one of them (separate-model baseline).
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

import numpy as np
import torch
from torch import nn

from netra_gold.schema_v2 import INDICATORS, INTENTS, load

from .modeling import batches, load_config, pick_device, set_seed


class MultiTaskModel(nn.Module):
    def __init__(self, encoder: nn.Module, hidden: int, heads: list[str], dropout: float = 0.1):
        super().__init__()
        self.encoder = encoder
        self.heads = heads
        self.drop = nn.Dropout(dropout)
        self.intent = nn.Linear(hidden, len(INTENTS)) if "intent" in heads else None
        self.indicators = nn.Linear(hidden, len(INDICATORS)) if "indicators" in heads else None

    def forward(self, **enc):
        h = self.drop(self.encoder(**enc).last_hidden_state[:, 0])
        return (self.intent(h) if self.intent is not None else None,
                self.indicators(h) if self.indicators is not None else None)


def targets(r: dict, allow_proposed: bool) -> dict | None:
    lab = r.get("gold")
    if lab is None and allow_proposed:
        lab = r.get("proposed_labels")
    if lab is None:
        return None
    y = np.zeros(len(INDICATORS), np.float32)
    for i in lab["indicators"]:
        y[INDICATORS.index(i)] = 1.0
    return {"intent": INTENTS.index(lab["intent"]), "indicators": y}


def text_of(r: dict) -> str:
    m = r["message"]
    parts = [f"From: {m.get('from_name') or ''} <{m.get('from_address') or ''}>"]
    if m.get("reply_to"):
        parts.append(f"Reply-To: {m['reply_to']}")
    if m.get("subject"):
        parts.append(f"Subject: {m['subject']}")
    return "\n".join(parts + [m["body"]])


def load_tier(path: Path, tiers: set[str], allow_proposed: bool) -> list[tuple[str, dict, float]]:
    if "/blind/" in str(path.resolve()):
        raise SystemExit("refusing to read gold/blind/ for training")
    rows = load(path)
    if any(r["tier"] == "locked_test" for r in rows):
        raise SystemExit(f"{path} contains locked_test records; training files must never contain them")
    out = []
    for r in rows:
        if r["tier"] in tiers or (allow_proposed and r["tier"] == "unassigned"):
            t = targets(r, allow_proposed)
            if t is not None:
                out.append((text_of(r), t, 1.0))
    return out


def build(cfg: dict, smoke: bool):
    from transformers import AutoModel, AutoTokenizer, BertConfig, BertModel
    tok = AutoTokenizer.from_pretrained(cfg["model_name"], revision=cfg.get("revision"))
    if smoke:  # tiny randomly initialised encoder: exercises the code path, no weight download
        enc = BertModel(BertConfig(vocab_size=len(tok), hidden_size=64, num_hidden_layers=2, num_attention_heads=2,
                                   intermediate_size=128, max_position_embeddings=512), add_pooling_layer=False)
        hidden = 64
    else:
        enc = AutoModel.from_pretrained(cfg["model_name"], revision=cfg.get("revision"))
        hidden = enc.config.hidden_size
    return tok, MultiTaskModel(enc, hidden, cfg["heads"])


def step_loss(model, out, batch_t, cfg, device, pos_weight):
    li, lb = out
    loss = torch.zeros((), device=device)
    if li is not None:
        loss = loss + nn.functional.cross_entropy(li, torch.tensor([t["intent"] for t in batch_t], device=device))
    if lb is not None:
        y = torch.tensor(np.stack([t["indicators"] for t in batch_t]), device=device)
        loss = loss + cfg.get("indicator_loss_weight", 1.0) * nn.functional.binary_cross_entropy_with_logits(lb, y, pos_weight=pos_weight)
    return loss


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--config", type=Path, required=True)
    ap.add_argument("--smoke", action="store_true")
    a = ap.parse_args()
    cfg = load_config(a.config)
    set_seed(cfg["seed"])
    device = pick_device(cfg.get("device", "auto"))
    allow_proposed = a.smoke
    data = Path(cfg["data_file"])
    tiers = {"human_train"} | ({"synthetic_dev"} if cfg.get("synthetic_dev_weight", 0) > 0 else set())
    train = load_tier(data, tiers, allow_proposed)
    val = load_tier(data, {"validation"}, allow_proposed)
    if a.smoke:
        train, val = train[: cfg.get("smoke_records", 16)], train[-8:]
    if not train:
        raise SystemExit("no training records with human gold labels yet (taxonomy v2). Nothing to train.")
    tok, model = build(cfg, a.smoke)
    model.to(device)
    y = np.stack([t["indicators"] for _, t, _ in train])
    pos_weight = torch.tensor(np.clip((len(y) - y.sum(0)) / np.maximum(y.sum(0), 1), 1, 20), device=device, dtype=torch.float32)
    opt = torch.optim.AdamW(model.parameters(), lr=cfg["learning_rate"], weight_decay=cfg["weight_decay"])
    steps = cfg.get("smoke_steps", 2) if a.smoke else None
    losses, t0, step = [], time.time(), 0
    model.train()
    for _epoch in range(1 if a.smoke else cfg["epochs"]):
        for chunk in batches(train, cfg["batch_size"]):
            enc = tok([x for x, _, _ in chunk], truncation=True, max_length=cfg["max_length"], padding=True, return_tensors="pt").to(device)
            loss = step_loss(model, model(**enc), [t for _, t, _ in chunk], cfg, device, pos_weight)
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), cfg["max_grad_norm"])
            opt.step()
            losses.append(loss.item())
            step += 1
            if steps and step >= steps:
                break
    model.eval()
    with torch.no_grad():
        enc = tok([x for x, _, _ in val], truncation=True, max_length=cfg["max_length"], padding=True, return_tensors="pt").to(device)
        li, lb = model(**enc)
    out_dir = Path(cfg["output_dir"]) / ("smoke-NOT_EVIDENCE" if a.smoke else "")
    out_dir.mkdir(parents=True, exist_ok=True)
    meta = {"config": cfg, "smoke": a.smoke, "device": str(device), "train_records": len(train), "val_records": len(val),
            "steps": step, "losses": [round(x, 4) for x in losses], "seconds": round(time.time() - t0, 2),
            "labels_used": "proposed (smoke test only, NOT EVIDENCE)" if a.smoke else "human gold only",
            "val_output_shapes": {"intent": list(li.shape) if li is not None else None,
                                  "indicators": list(lb.shape) if lb is not None else None},
            "all_finite": bool(np.isfinite(losses).all())}
    (out_dir / "run_meta.json").write_text(json.dumps(meta, indent=2) + "\n")
    if not a.smoke:
        torch.save(model.state_dict(), out_dir / "model.pt")
    print(json.dumps({k: v for k, v in meta.items() if k != "config"}, indent=2))


if __name__ == "__main__":
    main()
