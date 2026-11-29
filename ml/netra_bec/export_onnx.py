"""Export NETRA-BEC to ONNX and verify it.

Usage:
    python -m netra_bec.export_onnx --config configs/netra-bec-v0.1.json

Checks:
  1. export succeeds and `onnx.checker` passes;
  2. ONNX Runtime (CPU) logits match PyTorch (CPU) on every test record;
  3. the standalone `tokenizer.json` loaded through the `tokenizers` library
     (the same Rust core the Rust `tokenizers` crate uses) yields exactly the
     same input IDs as the Transformers tokenizer, so a Rust backend can tokenise
     identically;
  4. CPU latency per record (single, batch of 1).

Writes artifacts/<run>/onnx/{model.onnx,tokenizer.json,labels.json} and
reports/<run>/onnx_export.json. Nothing here touches the Rust backend.
"""

from __future__ import annotations

import argparse
import json
import shutil
import time
from pathlib import Path

import numpy as np
import onnx
import onnxruntime as ort
import torch
from tokenizers import Tokenizer
from transformers import AutoModelForSequenceClassification, AutoTokenizer

from .dataset import load_all
from .labels import LABELS
from .modeling import load_config


class LogitsOnly(torch.nn.Module):
    def __init__(self, model: torch.nn.Module) -> None:
        super().__init__()
        self.model = model

    def forward(self, input_ids: torch.Tensor, attention_mask: torch.Tensor) -> torch.Tensor:
        return self.model(input_ids=input_ids, attention_mask=attention_mask).logits


def export(model: torch.nn.Module, path: Path, sample: dict) -> str:
    wrapped = LogitsOnly(model).eval()
    args = (sample["input_ids"], sample["attention_mask"])
    try:
        batch, seq = torch.export.Dim("batch", min=1, max=64), torch.export.Dim("sequence", min=2, max=512)
        torch.onnx.export(
            wrapped, args, str(path), dynamo=True, input_names=["input_ids", "attention_mask"], output_names=["logits"],
            dynamic_shapes={"input_ids": {0: batch, 1: seq}, "attention_mask": {0: batch, 1: seq}},
        )
        return "torch.onnx.export(dynamo=True)"
    except Exception as dynamo_error:  # fall back to the TorchScript exporter
        print(f"dynamo export failed ({type(dynamo_error).__name__}: {dynamo_error}); trying TorchScript exporter")
        torch.onnx.export(
            wrapped, args, str(path), dynamo=False, opset_version=17, input_names=["input_ids", "attention_mask"],
            output_names=["logits"],
            dynamic_axes={"input_ids": {0: "batch", 1: "sequence"}, "attention_mask": {0: "batch", 1: "sequence"}},
        )
        return "torch.onnx.export(dynamo=False, opset=17)"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", type=Path, required=True)
    args = parser.parse_args()
    cfg = load_config(args.config)
    model_dir = Path(cfg["output_dir"]) / "best"
    out = Path(cfg["output_dir"]) / "onnx"
    out.mkdir(parents=True, exist_ok=True)
    onnx_path = out / "model.onnx"

    tok = AutoTokenizer.from_pretrained(model_dir)
    model = AutoModelForSequenceClassification.from_pretrained(model_dir).eval()
    sample = tok(["Please pay the invoice to our new account today."], return_tensors="pt")
    method = export(model, onnx_path, dict(sample))
    onnx.checker.check_model(str(onnx_path))
    shutil.copy(model_dir / "tokenizer.json", out / "tokenizer.json")
    (out / "labels.json").write_text(json.dumps(list(LABELS)) + "\n")

    texts = [r["text"] for r in load_all(Path(cfg["data_dir"]))["test"]]
    session = ort.InferenceSession(str(onnx_path), providers=["CPUExecutionProvider"])

    # Tokenizer parity: Rust-core tokenizer.json vs Transformers.
    rust_tok = Tokenizer.from_file(str(out / "tokenizer.json"))
    rust_tok.enable_truncation(max_length=cfg["max_length"])
    rust_tok.no_padding()
    mismatches = 0
    max_diff, agree, lat = 0.0, 0, []
    for text in texts:
        hf_ids = tok(text, truncation=True, max_length=cfg["max_length"])["input_ids"]
        rs_ids = rust_tok.encode(text).ids
        if hf_ids != rs_ids:
            mismatches += 1
        ids = np.array([rs_ids], dtype=np.int64)
        mask = np.ones_like(ids)
        start = time.perf_counter()
        onnx_logits = session.run(["logits"], {"input_ids": ids, "attention_mask": mask})[0]
        lat.append(time.perf_counter() - start)
        with torch.no_grad():
            pt_logits = model(input_ids=torch.tensor(ids), attention_mask=torch.tensor(mask)).logits.numpy()
        max_diff = max(max_diff, float(np.abs(onnx_logits - pt_logits).max()))
        agree += int(onnx_logits.argmax() == pt_logits.argmax())

    report = {
        "export_method": method,
        "onnx_checker": "passed",
        "onnx_file_mb": round(onnx_path.stat().st_size / 2**20, 1)
        + round(sum(p.stat().st_size for p in out.glob("model.onnx.data")) / 2**20, 1),
        "opset": [o.version for o in onnx.load(str(onnx_path), load_external_data=False).opset_import if o.domain in ("", "ai.onnx")],
        "records_compared": len(texts),
        "tokenizer_json_id_mismatches": mismatches,
        "max_abs_logit_diff_onnx_vs_pytorch": round(max_diff, 6),
        "argmax_agreement": round(agree / len(texts), 4),
        "onnxruntime_cpu_latency_ms": {"p50": round(float(np.percentile(lat, 50)) * 1000, 1),
                                       "p95": round(float(np.percentile(lat, 95)) * 1000, 1)},
        "onnxruntime_version": ort.__version__,
        "passed": mismatches == 0 and max_diff < 1e-3 and agree == len(texts),
    }
    report_dir = Path(cfg["report_dir"])
    report_dir.mkdir(parents=True, exist_ok=True)
    (report_dir / "onnx_export.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
