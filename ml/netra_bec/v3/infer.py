"""Local inference with a NETRA-BEC 0.3 bundle (PyTorch weights from model.safetensors; no worker,
no hosted LLM, no Laya). Advisory output only.

  python -m netra_bec.v3.infer --bundle artifacts/netra-bec-0.3.0 --probes netra_bec/v3/probes.jsonl
  python -m netra_bec.v3.infer --bundle artifacts/netra-bec-0.3.0 --body "Please pay today to our new account" --subject "Bank change"
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import torch

from netra_gold.schema_v2 import INDICATORS, INTENTS

from .evaluate import load_run
from .text import message_view, phishing_view


class Predictor:
    def __init__(self, bundle: Path, device: str = "cpu"):
        self.device = torch.device(device)
        self.meta, self.tok, self.model = load_run(bundle, self.device)
        m = json.loads((bundle / "manifest.json").read_text())
        self.thresholds = m["thresholds"]
        self.cfg = self.meta["config"]

    @torch.no_grad()
    def _run(self, text: str, max_len: int) -> dict:
        enc = self.tok(text, truncation=True, max_length=max_len, return_tensors="pt").to(self.device)
        return self.model(input_ids=enc["input_ids"], attention_mask=enc["attention_mask"])

    def predict(self, message: dict) -> dict:
        a = self._run(phishing_view(message.get("subject"), message["body"]), self.cfg["max_len_phishing"])
        b = self._run(message_view(message.get("from_name"), message.get("from_address"), message.get("reply_to"),
                                   message.get("subject"), message["body"]), self.cfg["max_len_message"])
        ph = float(a["phishing"].softmax(-1)[0, 1])
        pi = b["intent"].softmax(-1)[0].tolist()
        pind = b["indicators"].sigmoid()[0].tolist()
        order = sorted(range(len(INTENTS)), key=lambda i: -pi[i])
        return {"advisory": True, "authoritative": False,
                "phishing": {"score": round(ph, 4), "threshold": self.thresholds["phishing"], "label": "phishing" if ph >= self.thresholds["phishing"] else "benign"},
                "intent": {"label": INTENTS[order[0]], "probability": round(pi[order[0]], 4),
                           "alternatives": [{"label": INTENTS[i], "probability": round(pi[i], 4)} for i in order[1:3]]},
                "indicators_present": {INDICATORS[j]: round(p, 4) for j, p in enumerate(pind) if p >= self.thresholds["indicators"][INDICATORS[j]]}}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--bundle", type=Path, required=True)
    ap.add_argument("--probes", type=Path)
    ap.add_argument("--body")
    ap.add_argument("--subject")
    ap.add_argument("--from-address")
    a = ap.parse_args()
    p = Predictor(a.bundle)
    if a.probes:
        for line in a.probes.read_text(encoding="utf-8").split("\n"):
            if line.strip():
                r = json.loads(line)
                print(json.dumps({"id": r["id"], "origin": r["origin"], **p.predict(r["message"])}, ensure_ascii=False))
    elif a.body:
        print(json.dumps(p.predict({"body": a.body, "subject": a.subject, "from_address": a.from_address}), indent=2, ensure_ascii=False))


if __name__ == "__main__":
    main()
