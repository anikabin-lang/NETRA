"""CPU latency / memory benchmark (batch of 1, sequential) on a test split.

Usage:
    python -m netra_bec.benchmark --system tfidf      --config configs/netra-bec-v0.1.json
    python -m netra_bec.benchmark --system netra-bec  --config configs/netra-bec-v0.1.json   # needs onnx export

Run one system per process so peak RSS is attributable. Writes
reports/<run>/benchmark_<system>.json. TF-IDF is refit on the train split with
the same settings as evaluate.py, and also reports its ECE (not stored before).
"""

from __future__ import annotations

import argparse
import json
import resource
import time
from pathlib import Path

import numpy as np

from .dataset import load_all
from .evaluate import ece
from .modeling import label_ids, load_config, metrics


def peak_rss_mb() -> float:
    # macOS reports ru_maxrss in bytes.
    return round(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 2**20, 1)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", choices=["tfidf", "netra-bec"], required=True)
    ap.add_argument("--config", type=Path, required=True)
    a = ap.parse_args()
    cfg = load_config(a.config)
    data = load_all(Path(cfg["data_dir"]))
    test = data["test"]
    texts, y = [r["text"] for r in test], label_ids(test)
    lat = []
    t_load = time.perf_counter()
    if a.system == "tfidf":
        from sklearn.feature_extraction.text import TfidfVectorizer
        from sklearn.linear_model import LogisticRegression

        vec = TfidfVectorizer(analyzer="char_wb", ngram_range=(2, 5), min_df=2, sublinear_tf=True)
        clf = LogisticRegression(max_iter=2000, C=4.0, random_state=cfg["seed"])
        clf.fit(vec.fit_transform([r["text"] for r in data["train"]]), label_ids(data["train"]))
        load_s = time.perf_counter() - t_load
        probs = []
        for t in texts:
            s = time.perf_counter()
            probs.append(clf.predict_proba(vec.transform([t]))[0])
            lat.append(time.perf_counter() - s)
    else:
        import onnxruntime as ort
        from tokenizers import Tokenizer

        onnx_dir = Path(cfg["output_dir"]) / "onnx"
        tok = Tokenizer.from_file(str(onnx_dir / "tokenizer.json"))
        tok.enable_truncation(max_length=cfg["max_length"])
        so = ort.SessionOptions()
        so.intra_op_num_threads = 4
        sess = ort.InferenceSession(str(onnx_dir / "model.onnx"), so, providers=["CPUExecutionProvider"])
        load_s = time.perf_counter() - t_load
        probs = []
        for t in texts:
            s = time.perf_counter()
            ids = np.array([tok.encode(t).ids], dtype=np.int64)
            logits = sess.run(["logits"], {"input_ids": ids, "attention_mask": np.ones_like(ids)})[0][0]
            e = np.exp(logits - logits.max())
            probs.append(e / e.sum())
            lat.append(time.perf_counter() - s)
    P = np.array(probs)
    m = metrics(y, P.argmax(1).tolist())
    report = {
        "system": a.system, "run": cfg["run_name"], "n": len(texts), "threads": 4 if a.system == "netra-bec" else 1,
        "load_or_fit_s": round(load_s, 2),
        "latency_ms": {"p50": round(float(np.percentile(lat, 50)) * 1000, 2), "p95": round(float(np.percentile(lat, 95)) * 1000, 2)},
        "peak_rss_mb": peak_rss_mb(),
        "accuracy": m["accuracy"], "macro_f1": m["macro_f1"], "ece": ece(P, y),
    }
    out = Path(cfg["report_dir"]) / f"benchmark_{a.system}.json"
    out.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
