"""Export a trained NETRA-BEC 0.3 run into a versioned, self-contained release bundle.

  python -m netra_bec.v3.export --run artifacts/netra-bec-0.3-xlmr-shared --out artifacts/netra-bec-0.3.0

Bundle (git-ignored): model.safetensors, model.onnx (single file), tokenizer files,
encoder_config/, labels.json, preprocessing.json, thresholds.json, training_config.json,
dataset_manifest.json, evaluation*.json, onnx_export.json, parity_fixture.json,
manifest.json (read by the inference worker), MODEL_CARD.md and SHA256SUMS.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import time
from pathlib import Path

import numpy as np
import torch

from netra_gold.schema_v2 import INDICATORS, INTENTS

from .evaluate import load_run
from .model import PHISHING_LABELS
from .text import PREPROCESSING_VERSION, RULES
from .train import read

ML = Path(__file__).resolve().parents[2]


class OnnxWrapper(torch.nn.Module):
    def __init__(self, model):
        super().__init__()
        self.model = model

    def forward(self, input_ids, attention_mask):
        o = self.model(input_ids=input_ids, attention_mask=attention_mask)
        return o["phishing"], o["intent"], o["indicators"]


def sha256(p: Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--run", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    import onnx
    import onnxruntime as ort
    if a.out.exists():
        raise SystemExit(f"{a.out} exists; bundles are immutable (bump the version)")
    cpu = torch.device("cpu")
    meta, tok, model = load_run(a.run, cpu)
    cfg = meta["config"]
    if set(cfg["heads"]) != {"phishing", "intent", "indicators"}:
        raise SystemExit("export expects a shared three-head run")
    a.out.mkdir(parents=True)
    tmp = a.out / "tmp_export"
    tmp.mkdir()
    sample = tok(["hello world", "a slightly longer sample text for export"], padding=True, return_tensors="pt")
    batch, seq = torch.export.Dim("batch", min=1, max=64), torch.export.Dim("sequence", min=2, max=512)
    t0 = time.time()
    torch.onnx.export(OnnxWrapper(model).eval(), (sample["input_ids"], sample["attention_mask"]), str(tmp / "model.onnx"), dynamo=True,
                      input_names=["input_ids", "attention_mask"], output_names=["phishing", "intent", "indicators"],
                      dynamic_shapes={"input_ids": {0: batch, 1: seq}, "attention_mask": {0: batch, 1: seq}})
    m = onnx.load(str(tmp / "model.onnx"), load_external_data=True)
    onnx.checker.check_model(m)
    onnx.save(m, str(a.out / "model.onnx"), save_as_external_data=False)
    shutil.rmtree(tmp)
    export_s = time.time() - t0
    for f in a.run.iterdir():
        if f.name in ("model.safetensors", "tokenizer.json", "tokenizer_config.json", "special_tokens_map.json", "sentencepiece.bpe.model",
                      "evaluation.json", "evaluation_full.json", "thresholds.json"):
            shutil.copy2(f, a.out / f.name)
    shutil.copytree(a.run / "encoder_config", a.out / "encoder_config")
    (a.out / "training_config.json").write_text(json.dumps(meta, indent=2) + "\n")
    thresholds = json.loads((a.run / "thresholds.json").read_text())
    labels = {"phishing": list(PHISHING_LABELS), "intent": list(INTENTS), "indicators": list(INDICATORS)}
    (a.out / "labels.json").write_text(json.dumps(labels, indent=2) + "\n")
    (a.out / "preprocessing.json").write_text(json.dumps({
        "version": PREPROCESSING_VERSION, "rules": [[r.pattern, t] for r, t in RULES],
        "views": {"phishing": "normalise(subject + '\\n\\n' + body)",
                  "message": "From: <name> <[USERNAME]@domain> [| Reply-To: <[USERNAME]@domain>] + newline + phishing view"},
        "max_len": {"phishing": cfg["max_len_phishing"], "message": cfg["max_len_message"]},
        "known_quirks": ["the amount rule has no leading word boundary ('years 2020' -> 'yea[FINANCIAL_INFO]'); kept identical in training and inference"]},
        indent=2) + "\n")
    d = Path(cfg["data_dir"])
    (a.out / "dataset_manifest.json").write_text(json.dumps({
        "phishing": json.loads((d / "phishing/manifest.json").read_text()),
        "intent_indicators": json.loads((d / "intent/manifest.json").read_text())}, indent=2) + "\n")
    # Parity: PyTorch vs ONNX Runtime on real records from every evaluation source
    probes = [r["text"] for r in read(d / "phishing/test_in_source.jsonl")[:40]] + \
             [r["text"] for r in read(d / "phishing/test_heldout_source.jsonl")[:40]] + \
             [r["text"] for r in read(d / "intent/test_generated.jsonl")[::4]] + [r["text"] for r in read(d / "intent/eval_calibration.jsonl")]
    sess = ort.InferenceSession(str(a.out / "model.onnx"), providers=["CPUExecutionProvider"])
    max_diff, agree, lat, fixture = 0.0, 0, [], []
    for k, text in enumerate(probes):
        ml = cfg["max_len_phishing"] if k < 80 else cfg["max_len_message"]
        ids = tok(text, truncation=True, max_length=ml)["input_ids"]
        x = {"input_ids": np.array([ids], np.int64), "attention_mask": np.ones((1, len(ids)), np.int64)}
        s = time.perf_counter()
        o = sess.run(None, x)
        lat.append(time.perf_counter() - s)
        with torch.no_grad():
            p = model(torch.tensor(x["input_ids"]), torch.tensor(x["attention_mask"]))
        for j, key in enumerate(("phishing", "intent", "indicators")):
            max_diff = max(max_diff, float(np.abs(o[j] - p[key].numpy()).max()))
        agree += int(o[0].argmax() == p["phishing"].numpy().argmax() and o[1].argmax() == p["intent"].numpy().argmax())
        if k % 5 == 0:
            fixture.append({"text": text, "max_len": ml, "ids": ids, "phishing_logits": o[0][0].tolist(), "intent_logits": o[1][0].tolist(),
                            "indicator_logits": o[2][0].tolist()})
    (a.out / "parity_fixture.json").write_text(json.dumps(fixture, ensure_ascii=False) + "\n")
    report = {"export_method": "torch.onnx.export(dynamo=True), saved as a single file", "export_seconds": round(export_s, 1),
              "onnx_checker": "passed", "onnx_mb": round((a.out / "model.onnx").stat().st_size / 2 ** 20, 1),
              "safetensors_mb": round((a.out / "model.safetensors").stat().st_size / 2 ** 20, 1),
              "records_compared": len(probes), "max_abs_logit_diff": round(max_diff, 6), "argmax_agreement": round(agree / len(probes), 4),
              "onnxruntime_cpu_batch1_ms": {"p50": round(float(np.percentile(lat, 50)) * 1000, 1), "p95": round(float(np.percentile(lat, 95)) * 1000, 1)},
              "onnxruntime": ort.__version__, "passed": max_diff < 1e-3 and agree == len(probes)}
    (a.out / "onnx_export.json").write_text(json.dumps(report, indent=2) + "\n")
    worker_manifest = {
        "model_id": "netra-bec", "version": cfg["version"], "registry_status": "evaluated", "backbone": f"{cfg['backbone']}@{cfg['revision']}",
        "preprocessing": PREPROCESSING_VERSION, "onnx_file": "model.onnx", "onnx_sha256": sha256(a.out / "model.onnx"),
        "max_len_phishing": cfg["max_len_phishing"], "max_len_message": cfg["max_len_message"], "labels": labels,
        "thresholds": {"phishing": thresholds["phishing"]["threshold"], "indicators": thresholds["indicators"]},
        "threshold_basis": {"phishing": "MeAJOR validation split: highest recall with legitimate FPR <= 1%",
                            "indicators": "synthetic validation families: best F1 per label (0.5 where absent)"}}
    (a.out / "manifest.json").write_text(json.dumps(worker_manifest, indent=2) + "\n")
    shutil.copy2(ML / "netra_bec/v3/MODEL_CARD.md", a.out / "MODEL_CARD.md")
    sums = [f"{sha256(f)}  {f.relative_to(a.out)}" for f in sorted(a.out.rglob("*")) if f.is_file() and f.name != "SHA256SUMS"]
    (a.out / "SHA256SUMS").write_text("\n".join(sums) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
