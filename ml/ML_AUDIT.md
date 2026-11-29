# NETRA ML audit (2026-11-29)

Written by Claude. It covers every ML artefact in `ml/`. Each number is recomputed from stored files, and the
scripts are committed so anyone can re-run them. **No model is production-ready. No human-labelled data exists yet.**

Status words: *Implemented* (code exists and runs), *Verified* (re-run and matches), *Experimental* (runs, but the
evidence is synthetic or weak), *Not evidence* (dry runs and smoke tests).

## 1. What was inspected

| Area | Files |
|---|---|
| Synthetic text data | `data/netra-fraud-v0.1`, `v0.2` (git-ignored), `netra_bec/synth.py`, `DATASET_CARD.md` |
| NETRA-BEC (XLM-R) | `netra_bec/*.py`, `configs/netra-bec-v0.*.json`, `artifacts/netra-bec-v0.*` (checkpoints + ONNX), `reports/netra-bec-v0.*` |
| Baselines | TF-IDF (in `netra_bec/evaluate.py`), `netra_bec/linear_sweep.py`, `reports/linear-sweep-v0.1` |
| Laya | `laya-eval/` (evaluators, scorer, truncation check, results), `laya-eval/worker/` (shadow worker) |
| NETRA-Vision | `vision/*.py`, `reports/netra-vision-v0.1/` |
| Gold tooling | `gold/`, `netra_gold/` (v1 schema, annotation CLI, agreement, blind gate, evaluation harness, 318 drafts) |
| Backend contracts | `crates/netra-server/src/modules/risk_engine/{classifier,contracts}.rs` |

## 2. Re-verification of every reported number

`audit/verify_results.py` → `reports/audit/verified_results.json`. **All 8 checks match, and the dataset files match the SHA-256 recorded in training metadata.**

| Claim | Recomputed from | Result |
|---|---|---|
| NETRA-BEC v0.1: macro-F1 0.760, legit FPR 0.9667 (58/60) | `predictions_test.jsonl` | MATCH (acc 0.8139, fraud FNR 0.03) |
| NETRA-BEC v0.2: macro-F1 0.8745, legit FPR 0.4167 | `predictions_test.jsonl` | MATCH. **Not blind**: v0.2 test families were designed after v0.1 errors were seen |
| TF-IDF v0.1: macro-F1 0.8501, legit FPR 0.60 | deterministic refit | MATCH (fraud FNR 0.0467) |
| TF-IDF v0.2: macro-F1 0.9551 | deterministic refit | MATCH. Not blind |
| Laya English: macro-F1 0.5265, legit FPR 0.40 | `laya-eval/results/test.jsonl` | MATCH |
| Laya multilingual: macro-F1 0.3384, legit FPR 0.3833 | `laya-eval/results/ml_test.jsonl` | MATCH |
| Vision base (60): all-fields 28.3%, account 100%, bank-change 68.3% | `test60_base.json` | MATCH |
| Vision adapter (60): all-fields 76.7%, account 91.7%, bank-change 81.7% | `test60_adapter.json` | MATCH (81.7% was once misreported as 83.3%; fixed earlier) |

## 3. Findings

### 3.1 The synthetic benchmark cannot rank models or measure false positives (new)

`audit/reanalyse_ci.py` → `reports/audit/grouped_ci_v0.1.json`. The v0.1 test split has 360 rows but only
**12 scenario families, and only 2 of them are legitimate**. Rows in a family share a template, so the honest unit of
sampling is the family. With a family-level bootstrap:

| System | Macro-F1 (95% CI) | Legit FPR (95% CI) |
|---|---|---|
| NETRA-BEC v0.1 | 0.760 (0.441–0.827) | 0.967 (0.0–1.0) |
| TF-IDF | 0.850 (0.513–0.966) | 0.600 (0.0–1.0) |
| Laya English | 0.527 (0.290–0.630) | 0.400 (0.0–0.8) |

The intervals overlap heavily, and the legitimate FPR is unmeasurable (two families). Earlier statements such as
"TF-IDF beats NETRA-BEC" are true for these 360 rows but are **not generalisable**. OD-22 cannot be decided on this data.

### 3.2 Heavy templating within splits; no cross-split leakage (new)

`netra_gold/dedup.py` (MinHash-LSH on char-5 shingles, digits masked, exact Jaccard check) and
`netra_gold/split.py audit`:

| Dataset | Records | Near-dup pairs (Jaccard ≥ 0.8) | Crossing splits | Exact-dup groups | Family/template values crossing splits |
|---|---|---|---|---|---|
| synthetic v0.1 | 2395 | 1841 | **0** | 61 (0 crossing) | 0 of 60 |
| synthetic v0.2 | 2585 | 2276 | **0** | 73 (0 crossing) | 0 of 64 |
| gold drafts v1 | 318 | 293 | n/a (unassigned) | 10 | n/a |

The family split did prevent leakage. But each family is close to one template, so the effective sample size is
the number of families, not rows (§3.1).

### 3.3 Draft pool cannot be group-split yet (new)

`reports/audit/split-v2-drafts-*.json`:
- If vendor or sender domain is a group key, 296 of 318 drafts fall into **one** component. The draft generator
  reuses a small set of fictional vendors across every scenario.
- With only template and lineage keys, plus near-duplicate linking, there are just 13 components. Validation then
  receives only 2 of 7 scenarios.

Fix in the Gold plan: each tier gets disjoint vendor and domain pools, and each scenario has at least 4 independent
templates or authors.

### 3.4 v1 indicator suggestions leaked business context (new, fixed in v2)

The four `BANKCHG-*` families share one message template and differ only in context. v1 suggested
`suspicious_payment_instruction` only for the look-alike family. A text-only indicator that depends on context
teaches a model to guess context from wording.
- **v2 migration:** indicators are re-derived from text, the same for the same template in all four families
  (`reports/audit/migration-v2.json`).
- **v2 context anomalies:** decided separately, by deterministic checks.

### 3.5 Other known weaknesses (previously documented, re-confirmed)

- **Labels:**
  - All labels so far are generator labels or Claude suggestions; the §8.5 "manual check" was a Claude self-review.
  - **No human has labelled anything.**
  - The 6-class target mixes "what is asked" with "is it fraud". That is wrong for context-dependent cases (D-036).
- **Calibration:** ECE 0.172 (NETRA-BEC v0.1), 0.186 (TF-IDF), 0.433 (Laya multilingual). None is usable as a probability.
- **Languages:** templated Hinglish and Devanagari text, written by one author style. No real code-mixing noise.
- **Channels:** no OCR or screenshot text in the text data.
- **NETRA-Vision:**
  - 60 rendered (not photographed) images.
  - The adapter misreads account numbers on 5 of 60 (p = 0.0625 vs base).
  - Unsafe for beneficiary extraction.
- **Laya:**
  - The multilingual checkpoint ships with unfitted temperatures.
  - The Node package can't load it.
  - Zero-shot quality is far below the baselines.
  - Shadow only (D-037).

## 4. What is reliable, experimental, or must improve

| Item | Status | Why |
|---|---|---|
| Reported metrics reproduce from stored artefacts | **Verified** | §2 |
| Synthetic generator, family split, no cross-split leakage | Verified (narrow) | §3.2 |
| ONNX export of NETRA-BEC (tokenizer parity, opset 20) | Verified | §7.6 of AI_ML_DESIGN |
| Backend guard rails (registry; only `Adopted` → `AdoptedSignal`; shadow type separation) | Implemented + tested | `contracts.rs` |
| Blind-test gate, seal, access log | Implemented + tested | `netra_gold/blind.py` |
| NETRA-BEC v0.1/v0.2, TF-IDF, linear sweep | **Experimental** | Synthetic-only; CIs too wide (§3.1) |
| Laya (both) | Experimental, shadow only | Poor zero-shot results |
| NETRA-Vision adapter | Experimental | Small, rendered test; account misreads |
| Gold dry-run numbers (`reports/gold-v1-dryrun`) | **Not evidence** | Scored on Claude suggestions |
| v2 smoke runs (`artifacts/smoke-v2-*`) | **Not evidence** | Tiny random encoder; proposed labels |
| **Must improve first** | — | Human gold labels (OD-23); disjoint vendor/domain pools per tier; ≥ 4 templates or authors per scenario; legitimate hard negatives from many sources; locked human-written test; real OCR/screenshot text |

## 5. Foundation added in this phase

| Component | File | Tests |
|---|---|---|
| Taxonomy v2 (A intents, B indicators, C context anomalies) | `NETRA_ML_TAXONOMY.md`, `netra_gold/taxonomy_v2.json` | Rust test checks parity |
| v2 schema: provenance, tiers, group keys, proposed-vs-gold | `netra_gold/schema_v2.py` | 11 |
| Context-anomaly reference checks (never guessed) | `netra_gold/context_checks.py` | 2 |
| v1 → v2 migration (new file; v1 untouched) | `netra_gold/migrate_v2.py` → `gold/drafts/nfmd-v2-drafts.jsonl` | 1 |
| Dedup and near-dup | `netra_gold/dedup.py` | via split tests |
| Group splitter and leakage audit | `netra_gold/split.py` | 3 |
| Metrics (grouped CIs, validation-only thresholds, calibration, slices, robustness) | `netra_gold/metrics.py` | 4 |
| Adversarial perturbations | `netra_gold/perturb.py` | 1 |
| Annotation CSV/JSONL I/O, kappa, adjudication; offline HTML annotator | `netra_gold/annotation_io.py`, `build_annotator.py` | 3 |
| Multi-task / separate-head training (prepared; smoke-tested only) | `netra_bec/multitask.py`, `configs/netra-bec-v2-*.json` | smoke runs |
| Re-verification and grouped CIs | `audit/verify_results.py`, `audit/reanalyse_ci.py` | run outputs in `reports/audit/` |

## 6. NETRA-BEC 0.3 and document intelligence (2026-11-29, D-041 to D-044)

**Nothing here is production-ready or adopted. No human-reviewed labels exist.** Registry: `netra-bec 0.3.2` is
`Evaluated`; `0.3.0` is `Trained`.

### 6.1 Checkpoint recovery

- **File:** `artifacts/netra-bec-0.3-xlmr-shared/model.safetensors`, SHA-256 `5760b8b2e85941ce1f47aa8cc8500aa2608d6274997459d06a5587b29d11cb3d`.
- **State:** 203 tensors, 3 heads. Now read-only.
- **Configuration recovered** from `configs/netra-bec-0.3-xlmr-shared.json` (last written 01:00:08, run started
  01:00:13) and `train_log.jsonl`. The metadata is marked `reconstructed`.
- **Diagnostic validation** (`recovery_meta.json`, validation only): outputs finite;
  - phishing: AUPRC 0.990, false alarms 0.98%, missed 10.0% at the validation threshold;
  - intent macro-F1 0.48; indicator micro-F1 0.45.
- **Decision:** initialise a new run from these weights with a fresh optimizer (the optimizer state was lost).

### 6.2 Training (M2, MPS, one process at a time)

| Run | What | Batch | Max length | Peak MPS driver | Time | Validation selection score |
|---|---|---|---|---|---|---|
| 0.3 epoch 1 (interrupted) | shared XLM-R, 3 heads | 8 × 2 | 256 / 192 | ~12 GB (killed) | ~17 min | lost |
| 0.3.1 r2 | + 1 epoch from epoch-1 weights, fixed padding | 4 × 4 | 192 / 160 | 6.5 GB | 11.3 min | 0.640 (old labels) |
| **0.3.2 r3** | encoder + phishing head frozen; intent/indicator heads retrained on `netra-aug-1.1` | 4 × 4 | 192 / 160 | 2.2 GB | 1.8 min | **0.509** |
| XLM-R separate message model | intent + indicators only, full fine-tune | 4 × 4 | 160 | — | 6.4 min | 0.431 |
| IndicBERT v2 separate message model | same | 4 × 4 | 160 | — | 7.1 min | 0.484 |

**Memory fixes:**
- fixed-length padding (constant shapes);
- MPS watermarks 0.7 / 0.5, a stricter cap than the default, never unlimited;
- `torch.mps.empty_cache()` every 50 steps;
- a free-memory guard that saves and stops;
- metadata written atomically at start, every 150 steps and every epoch;
- optimizer state saved at epoch end.

**Selection on validation only** (n = 45 synthetic records for Tasks B/C, so differences are noisy): the shared
model was best. IndicBERT beat XLM-R as a separate message model; a shared IndicBERT run is the next experiment.

### 6.3 Data

| Source | Records | Labels | Use |
|---|---|---|---|
| MeAJOR v2.0 (CC BY 4.0, MD5 verified) | 104,387 usable: train 48,352 · validation 6,422 · in-source test 6,422 · TREC-07 held-out 43,191 | public dataset label 0/1 (mostly **spam**, from TREC 2005–07) | Task A. Training used a **6,000-email stratified subsample** |
| NFMD v2 drafts (Claude) | 288 train + 30 calibration (never trained) | Claude-proposed, unverified | Tasks B/C |
| Generated (`netra_bec.v3.augment`, `netra-aug-1.1`) | 252 (28 families; train 135 · validation 45 · test 72) | generator specification | Tasks B/C, only to close demonstrated gaps |

**Task B/C training mix:** 288 drafts (68%) + 135 generated (32%) = 423 records, oversampled ×4 against 6,000
public emails.

**Label fix found by error analysis:** URGENT-UPI and REMINDER-UPI were relabelled to
`supplier_bank_detail_change` by taxonomy precedence.

### 6.4 Results (each test set scored once, after selection)

| Task A: generic suspicious-email/spam signal (MeAJOR; not BEC) | AUPRC | Legit FPR (95% CI) | Missed phishing/spam | ECE |
|---|---|---|---|---|
| NETRA-BEC 0.3.2, in-source test (n = 6,422) | 0.992 | 0.88% (0.58–1.19) | 7.7% | 0.023 |
| NETRA-BEC 0.3.2, **TREC-07 held-out source** (n = 43,191) | 0.989 | 0.89% (0.65–1.19) | **19.2%** | 0.046 |
| TF-IDF word+char, in-source | 0.995 | 1.35% | 4.7% | — |
| TF-IDF word+char, TREC-07 held-out | 0.974 | 2.2% | 23% | — |

- **Threshold:** 0.998, chosen on validation for legitimate FPR ≤ 1%.
- **In-source:** TF-IDF misses less (4.7% vs 7.7%).
- **Under source shift:** the transformer is better on both error types (FPR 0.89% vs 2.2%, missed 19% vs 23%)
  and on AUPRC.
- **Non-English TREC-07 slices are small and unstable,** e.g. German, n = 201, 24% false alarms.
- **No Hindi or Hinglish public data exists,** so Task A is untested on Indian languages.

| Tasks B/C (synthetic, Claude-written) | Intent macro-F1 | Indicator micro-F1 |
|---|---|---|
| NETRA-BEC 0.3.2, unseen generated families (n = 72) | 0.599 (CI 0.52–0.66) | 0.352 |
| TF-IDF best, same set, corrected labels | 0.506 | 0.398 |
| NETRA-BEC 0.3.2, calibration drafts (template-seen) | 1.0, not meaningful | 1.0 |

- **Unseen-family per-class F1:**
  - `urgent_payment_request` 0.0 and `executive_payment_instruction` 0.0 (one training family each);
  - `link_attachment` 1.0;
  - `other_unknown` 0.95;
  - `credential_request` 0.88;
  - bank change 0.80.
- **Intent ECE 0.26:** overconfident.
- **Accuracy by language:** en 0.75, hi 0.63, hi-Latn 0.42.
- **Unsupported in practice:** there is too little data for reliable `urgent_payment_request`,
  `executive_payment_instruction` and `payment_reminder` on unseen phrasing, and indicator performance is weak
  overall.

**Twelve manual probes** (unlabelled, `reports/netra-bec-v3/probe_outputs_0.3.2.json`):
- sensible on bank change, MD impersonation, Hindi phishing intent, fragments and gift cards;
- wrong on the ERP approval request, prize-scam intent and the Hindi reminder;
- missed the UPI channel cue.

### 6.5 Artefacts

`artifacts/netra-bec-0.3.2/` (git-ignored):
- `model.safetensors` 1,058 MB;
- `model.onnx` 1,060 MB, single file, SHA-256 `0e0517b66d4d4d0c94610210ef5df93d25c867b310a2e259f4592e4352a57717`;
- tokenizer, `labels.json`, `preprocessing.json`, `thresholds.json`, `training_config.json`,
  `dataset_manifest.json`, `evaluation*.json`, `onnx_export.json`, `parity_fixture.json`, `MODEL_CARD.md`,
  `SHA256SUMS`.

**ONNX vs PyTorch:** max logit difference 5.4e-5 over 128 real records. **JS worker vs Python:** 0 tokenizer
mismatches, logit difference 0.0.

**Latency and memory:**
- ONNX Runtime CPU batch 1: p50 63 ms, p95 109 ms.
- Worker per request: 18–411 ms including sentence-occlusion explanations; about 3 GB RSS during inference.

### 6.6 Document intelligence and vision

- **OCR pipeline:** see `ml/doc/README.md`. Synthetic fixture CER is 0.016–0.047 and field exact-match 0.95–1.00
  (a development set, optimistic).
- **Tesseract:** not installed (would be a system-wide install).
- **PaddleOCR-VL-1.6:** runs on the M2 (7.5 s per page, 2.5 GB); evaluated, not integrated.
- **DINOv2 ViT-S/14** (Apache-2.0, rev `ed25f3a3`):
  - near-duplicate retrieval top-1 **72%**, margin 0.007, because different invoices on one template score
    0.98–0.99 similarity;
  - **not integrated:** it captures layout, not content;
  - 39 ms per image on CPU, 535 MB.
- **SigLIP2-base and Grounding-DINO-tiny:** licences and sizes checked (Apache-2.0; 1.5 GB / 1.4 GB). **Not
  evaluated** this session: no NETRA task that OCR + QR + fields doesn't already cover justified the download and
  memory. Optional research.
- **NETRA-Vision adapter** (LoRA on Qwen3.5-2B-4bit): preserved untouched. Its restrictions (account numbers never
  trusted) are enforced by type. There are no Qwen2.5-VL artefacts.
- **Audio:** not implemented.
