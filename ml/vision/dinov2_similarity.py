"""DINOv2 ViT-S/14 visual embeddings for near-duplicate evidence matching (NOT OCR, NOT fraud detection).
Evaluates retrieval on SYNTHETIC fixtures: each degraded variant must retrieve its own original among
invoices that share one visual template (the hard case).

  HF_HOME=.hf-cache .venv/bin/python vision/dinov2_similarity.py --fixtures doc/fixtures/generated --out reports/vision-dinov2/similarity.json
"""

from __future__ import annotations

import argparse
import io
import json
import resource
import time
from pathlib import Path

import numpy as np
import torch
from PIL import Image, ImageFilter

MODEL, REV = "facebook/dinov2-small", "ed25f3a31f01632728cabb09d1542f84ab7b0056"


def variants(img: Image.Image) -> dict[str, Image.Image]:
    w, h = img.size
    buf = io.BytesIO()
    img.save(buf, "JPEG", quality=35)
    return {"rotated_90": img.rotate(-90, expand=True), "skewed_4deg": img.rotate(4, expand=False, fillcolor="white"),
            "low_res": img.resize((int(w * .4), int(h * .4))), "jpeg_q35": Image.open(io.BytesIO(buf.getvalue())).convert("RGB"),
            "blur": img.filter(ImageFilter.GaussianBlur(2)), "crop_top_70pct": img.crop((0, 0, w, int(h * .7)))}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixtures", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    from transformers import AutoImageProcessor, AutoModel
    t0 = time.time()
    proc = AutoImageProcessor.from_pretrained(MODEL, revision=REV)
    model = AutoModel.from_pretrained(MODEL, revision=REV, use_safetensors=True).eval()
    load_s = time.time() - t0

    @torch.no_grad()
    def emb(im):
        out = model(**proc(images=im.convert("RGB"), return_tensors="pt"))
        v = out.last_hidden_state[:, 0]  # CLS
        return torch.nn.functional.normalize(v, dim=-1)[0].numpy()

    docs = sorted(p for p in a.fixtures.glob("invoice_*.png") if "3pages" not in p.name)
    originals = {p.stem: emb(Image.open(p)) for p in docs}
    rows, lat = [], []
    for p in docs:
        for kind, im in variants(Image.open(p).convert("RGB")).items():
            s = time.perf_counter()
            e = emb(im)
            lat.append(time.perf_counter() - s)
            sims = {k: float(e @ v) for k, v in originals.items()}
            best = max(sims, key=sims.get)
            rows.append({"query": p.stem, "variant": kind, "top1": best, "correct": best == p.stem,
                         "sim_same": round(sims[p.stem], 4), "sim_best_other": round(max(v for k, v in sims.items() if k != p.stem), 4)})
    cross = [float(originals[x] @ originals[y]) for i, x in enumerate(originals) for y in list(originals)[i + 1:]]
    out = {"model": MODEL, "revision": REV, "licence": "Apache-2.0", "params_m": round(sum(p.numel() for p in model.parameters()) / 1e6, 1),
           "note": "SYNTHETIC fixtures sharing one template; similarity is not proof of identity or fraud",
           "top1_accuracy": round(float(np.mean([r["correct"] for r in rows])), 4), "n_queries": len(rows),
           "mean_margin_same_minus_best_other": round(float(np.mean([r["sim_same"] - r["sim_best_other"] for r in rows])), 4),
           "original_vs_original_similarity": [round(c, 4) for c in cross], "rows": rows,
           "load_s": round(load_s, 1), "cpu_ms_per_image_p50": round(float(np.percentile(lat, 50)) * 1000, 1),
           "peak_rss_mb": round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 2 ** 20)}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(out, indent=2) + "\n")
    print(json.dumps({k: v for k, v in out.items() if k != "rows"}, indent=1))
    for r in rows:
        if not r["correct"]:
            print("MISS", r)


if __name__ == "__main__":
    main()
