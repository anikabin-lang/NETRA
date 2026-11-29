"""Small controlled benchmark of PaddleOCR-VL-1.6 (Apache-2.0, rev 132c45f52c0a) via MLX-VLM on the M2.
Runs in ml/vision/.venv (mlx-vlm 0.8.1). SYNTHETIC fixtures; 2 images only.

  HF_HOME=ml/.hf-cache ml/vision/.venv/bin/python ml/doc/vlm_benchmark.py --fixtures ml/doc/fixtures/generated --out ml/reports/doc-v1/paddleocr_vl.json
"""
import argparse, json, re, time, unicodedata
from pathlib import Path


def norm(t):
    return re.sub(r"\s+", " ", unicodedata.normalize("NFC", t)).strip()


def lev(a, b):
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixtures", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    import mlx.core as mx
    from mlx_vlm import generate, load
    from mlx_vlm.prompt_utils import apply_chat_template
    import os
    path = str(next(Path(os.environ["HF_HOME"], "hub", "models--PaddlePaddle--PaddleOCR-VL-1.6", "snapshots").glob("132c45f52c0a*")))  # pinned snapshot dir
    t0 = time.time()
    model, processor = load(path)
    load_s = time.time() - t0
    rows = []
    for name in ("invoice_en", "invoice_hi"):
        img = str(a.fixtures / f"{name}.png")
        ref = (a.fixtures / f"{name}.txt").read_text()
        prompt = apply_chat_template(processor, model.config, "OCR:", num_images=1)
        t1 = time.time()
        out = generate(model, processor, prompt, image=[img], max_tokens=1500, temperature=0.0, verbose=False)
        text = getattr(out, "text", out)
        secs = time.time() - t1
        r, h = norm(ref), norm(text)
        rows.append({"doc": name, "seconds": round(secs, 1), "cer": round(lev(r, h) / max(1, len(r)), 4),
                     "wer": round(lev(r.split(), h.split()) / max(1, len(r.split())), 4), "chars_out": len(text),
                     "devanagari_chars_out": sum("ऀ" <= c <= "ॿ" for c in text), "sample": text[:300]})
        print(json.dumps({k: v for k, v in rows[-1].items() if k != "sample"}), flush=True)
    res = {"model": "PaddlePaddle/PaddleOCR-VL-1.6", "revision": "132c45f52c0a", "licence": "Apache-2.0", "runtime": "mlx-vlm 0.8.1 (bf16)",
           "load_s": round(load_s, 1), "peak_memory_gb": round(mx.get_peak_memory() / 1e9, 2), "rows": rows,
           "note": "2 SYNTHETIC rendered invoices only; compare with PaddleOCR mobile on the same images in ocr_eval.json"}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(res, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps({k: v for k, v in res.items() if k != "rows"}))


if __name__ == "__main__":
    main()
