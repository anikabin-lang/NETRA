# NETRA ML (offline only)

Offline experiments for NETRA's own models. Nothing here is a runtime service. The Rust backend stays the only
application server (D-016). Design: [docs/AI_ML_DESIGN.md §7](../docs/AI_ML_DESIGN.md).

| Track | What | Status |
|---|---|---|
| **A: NETRA-BEC** (mandatory) | Fine-tuned `FacebookAI/xlm-roberta-base` 6-class text classifier over text extracted from evidence | Trained and evaluated locally (v0.1, v0.2). See `reports/` |
| **B: NETRA-Vision** (optional) | LoRA on a small vision-language model with MLX-VLM | Feasibility experiment, see `vision/` and `reports/netra-vision-v0.1/` |

## ML foundation (taxonomy v2, 2026-11-29)

**No human-labelled data exists yet; nothing here is production-ready.** Start with
[ML_AUDIT.md](ML_AUDIT.md), [NETRA_ML_TAXONOMY.md](NETRA_ML_TAXONOMY.md), [GOLD_DATASET_PLAN.md](GOLD_DATASET_PLAN.md)
and [EXPERIMENT_PLAN.md](EXPERIMENT_PLAN.md).

```sh
.venv/bin/python audit/verify_results.py --out reports/audit/verified_results.json   # re-verify every reported number
.venv/bin/python -m netra_gold.schema_v2 gold/drafts/nfmd-v2-drafts.jsonl            # validate v2 records
.venv/bin/python -m netra_gold.dedup FILE.jsonl --out report.json                     # exact + near duplicates
.venv/bin/python -m netra_gold.split assign POOL.jsonl --out assignment.json          # group split (no leakage)
.venv/bin/python -m netra_gold.split audit POOL.jsonl --fold-field tier               # leakage audit
.venv/bin/python -m netra_gold.annotation_io export --file POOL.jsonl --out tasks.csv # annotation sheet (proposals hidden)
.venv/bin/python -m netra_gold.build_annotator --out gold/annotator/annotator.html    # offline annotation page
.venv/bin/python -m netra_gold.perturb --in POOL.jsonl --out challenge.jsonl          # adversarial_challenge tier
.venv/bin/python -m netra_bec.multitask --config configs/smoke-v2-xlmr.json --smoke   # smoke test only (NOT EVIDENCE)
.venv/bin/python -m unittest discover -s tests -t .                                   # 43 tests
```

### Calibration sprint (2026-11-29)

Batch `calibration/calib-01` (30 drafts, two reviewer packets) is ready. **0 human submissions.** See
[calibration/README.md](calibration/README.md), [calibration/TAXONOMY_APPROVAL.md](calibration/TAXONOMY_APPROVAL.md)
(P-017 pending), [HUMAN_AUTHORING_WORKLIST.md](HUMAN_AUTHORING_WORKLIST.md) and
[TRAINING_READINESS.md](TRAINING_READINESS.md).

```sh
.venv/bin/python -m netra_gold.calibration status --batch-dir calibration/calib-01
.venv/bin/python -m netra_gold.calibration import --batch-dir calibration/calib-01 --reviewer REVIEWER_01 --submission FILE
.venv/bin/python -m netra_gold.calibration adjudication-packet --batch-dir calibration/calib-01
.venv/bin/python -m netra_gold.calibration report --batch-dir calibration/calib-01
.venv/bin/python -m netra_gold.gaps --pool gold/drafts/nfmd-v2-drafts.jsonl --out reports/audit/coverage-gaps-v2.json
NETRA_PUPPETEER_CORE=/path/to/puppeteer-core node tests/browser/annotator_e2e.mjs   # real-browser E2E (optional dep)
```

## Environment (isolated; nothing installed globally)

```sh
cd ml
UV_PYTHON=/opt/homebrew/bin/python3.12 uv sync         # creates ml/.venv from pyproject.toml / uv.lock
export HF_HOME=$PWD/.hf-cache                          # model downloads stay inside ml/ (git-ignored)
```
Vision track (separate environment): `cd ml/vision && uv venv .venv --python /opt/homebrew/bin/python3.12 && uv pip install --python .venv/bin/python -r requirements.txt`.

## NETRA-BEC pipeline

```sh
.venv/bin/python -m netra_bec.synth   --out data/netra-fraud-v0.2               # generate dataset (deterministic)
.venv/bin/python -m netra_bec.dataset --data data/netra-fraud-v0.2 --report reports/netra-bec-v0.2/dataset_report.json
.venv/bin/python -m netra_bec.train    --config configs/netra-bec-v0.2.json     # ~9 min on M2/16 GB (MPS)
.venv/bin/python -m netra_bec.evaluate --config configs/netra-bec-v0.2.json     # test metrics + baselines
.venv/bin/python -m netra_bec.export_onnx --config configs/netra-bec-v0.2.json  # ONNX + parity checks
```

| Path | Content | In Git? |
|---|---|---|
| `netra_bec/` | labels, synthetic generator, dataset validation, training, evaluation, ONNX export | yes |
| `configs/` | training configurations (fixed seed) | yes |
| `DATASET_CARD.md` | schema, labelling guide, splits, known weaknesses | yes |
| `reports/<run>/` | dataset report, training metadata, evaluation (JSON + Markdown), test predictions, ONNX report | yes (small) |
| `data/` | generated JSONL | no (reproducible) |
| `artifacts/` | checkpoints (~1.1 GB each), ONNX files, logs | no |
| `.hf-cache/` | downloaded base models | no |

**Do not run training while other heavy work is running.** On this 16 GB machine the MPS driver reserves about
8 GB during training.
