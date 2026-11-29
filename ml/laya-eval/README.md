# Laya evaluation (isolated; not part of the NETRA app)

Zero-shot evaluation of **`@receptron/laya`** (https://github.com/receptron/laya, MIT) on NETRA's synthetic held-out
test split. Laya is a typed *decision* model (encoder + decision head; `choice` / `score` / `noul` answers with
probabilities in one forward pass), not a generative chatbot. It takes **text or JSON state only**. In NETRA it could
only ever see text and structured fields that were already extracted from evidence.

**Verdict (2026-11-28): evaluated, not adopted. Runs only as an isolated SHADOW worker (D-037).** See [docs/AI_ML_DESIGN.md §8](../../docs/AI_ML_DESIGN.md).

## Exact versions

| Item | Value |
|---|---|
| npm package | `@receptron/laya` **0.2.0** (pinned exactly; `onnxruntime-node` 1.31.1, `@huggingface/tokenizers` 0.2.0) |
| English ONNX bundle | Hugging Face `receptron/laya-onnx` @ **`d42786bdff8a7550316339c5fbf8f46caa83ea1b`** (Apache-2.0; 1.61 GB; `max_len` 512, `head_max_len` 192) |
| Multilingual checkpoint | `convaiinnovations/laya` @ **`246177e5cb70334c9831c0730864a93c836aac8f`**, `multilingual/` (Apache-2.0; mmBERT-base encoder; `max_len` 1024; **unfitted temperatures [1,1,1]**) |
| Runtime | Node **v26.7.0** on macOS 26.4.1, Apple M2, 16 GB |

The published ONNX repo contains **only the English bundle**. `@receptron/laya` 0.2.0 **cannot load the multilingual
checkpoint**: it hard-codes `[CLS]/[SEP]/[MASK]/[PAD]`, while mmBERT uses `<bos>/<eos>/<mask>/<pad>`. The
multilingual model was therefore exported with the vendored upstream script (`vendor/export_onnx.py`; max logit
difference vs PyTorch 1.2e-5) and **evaluated with the official Python reference** (`evaluate_python_ref.py`).

`npm install` flagged `onnxruntime-node`'s postinstall script. It only downloads CUDA binaries, so it was **denied**
(`npm install-scripts deny onnxruntime-node`). The macOS arm64 binaries ship in the package.

## Files

| File | Purpose |
|---|---|
| `questions.json` (+ `questions.mjs`) | The four typed questions (A `choice` over the six NETRA classes, B 4-level suspiciousness `score`, C needs-verification `noul`, D ambiguity `noul`), shared by every runner |
| `evaluate.mjs` | Node evaluator: one `systemOne` call per record; stores all probabilities, latency, memory |
| `truncation_check.mjs` | Measures what each question really sees (uses the package's own `buildSequence`). **0 records truncated** |
| `evaluate_python_ref.py` | Multilingual checkpoint via the Python reference implementation |
| `score.py` | Metrics with NETRA's metric code; routing threshold chosen on validation only |
| `compare_all.py` | TF-IDF vs NETRA-BEC v0.1 vs Laya (English, multilingual) on the identical 360 records |
| `results/` | Raw outputs (IDs, labels, probabilities; no evidence text) |
| `vendor/` | Upstream export script + MIT licence |

## Reproduce

```sh
cd ml/laya-eval && npm ci                                           # package-lock pins 0.2.0
LAYA_CACHE=../.laya-cache node evaluate.mjs --split validation --out results/validation.jsonl
LAYA_CACHE=../.laya-cache node evaluate.mjs --split test --out results/test.jsonl
LAYA_CACHE=../.laya-cache node truncation_check.mjs --split test --out results/test.truncation.json
cd .. && .venv/bin/python laya-eval/score.py --val laya-eval/results/validation.jsonl --test laya-eval/results/test.jsonl --out reports/laya-eval-v0.1
.venv/bin/python laya-eval/compare_all.py --out reports/model-comparison-v0.1
```

Weights (`ml/.laya-cache/`, about 3.6 GB including the multilingual source and export) and `node_modules/` are
git-ignored.

## Shadow worker (`worker/`)

```sh
cd ml/laya-eval
LAYA_WORKER_TOKEN=$(openssl rand -hex 24) LAYA_CACHE=../.laya-cache node worker/main.mjs   # 127.0.0.1:8787
node --test worker/app.test.mjs                                                            # stub-model tests
```

`POST /v1/shadow/infer` (Bearer token) with `{"request_id": "...", "evidence": {"message": {"from_address", "subject",
"body"}, "extracted": {...optional}}}` returns `netra.laya-shadow.v1` answers for the server-side question set
`netra-shadow-v1`. `GET /healthz`. Measured on the M2: RSS about 2.3 GB, about 6–8.5 s per request. Output is
research-only and never authoritative (see docs/AI_ML_DESIGN.md §9.4).
