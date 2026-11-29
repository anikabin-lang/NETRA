# NETRA text-model experiment plan (taxonomy v2)

**Status: Proposed. Nothing in this plan has been run, except the smoke tests listed in §6.** Experiments start only
once the Gold v1 pool has human gold labels: at least the calibration round plus ≥ 250 reviewed `human_train` and
≥ 80 `validation` records, split with `split audit` reporting no leakage.

Readiness checklist (must be complete first): [TRAINING_READINESS.md](TRAINING_READINESS.md).

## 1. Questions

1. Which encoder best predicts **intent** (11-way) and **manipulation indicators** (11 multi-label) on human-reviewed
   en, Hinglish and Devanagari text?
2. Is one **multi-task** model (shared encoder, two heads) as good as **separate** models? It is cheaper to serve.
3. Does a cheap linear model match the transformers, as TF-IDF did on synthetic data?
4. How robust is each model to character-level evasion (homoglyphs, zero-width characters, spacing)?
5. How well does rule-based case assessment over A + B + C agree with human case labels, end-to-end?

## 2. Candidates (checked 2026-11-29)

| ID | Model | Exact checkpoint | Licence (checked) | Size / fit on M2 16 GB |
|---|---|---|---|---|
| C1 | XLM-R base (NETRA-BEC lineage) | `FacebookAI/xlm-roberta-base` @ `e73636d4f797dec63c3081bb6ed5c7b0bb3f2089` | MIT (HF card) | 278M params, 1.12 GB safetensors. Already cached; trained before in 522–546 s per run (4 epochs, 1.9k rows, MPS) |
| C2 | AI4Bharat IndicBERT v2 | `ai4bharat/IndicBERTv2-MLM-only` @ `8598f13fe52443bc3fc054fcd665944560145b5c` | MIT (HF card **and** github.com/AI4Bharat/IndicBERT LICENSE) | BERT base, 278M params, vocab 250k, max 512. 1.12 GB `pytorch_model.bin` (pickle format, no safetensors: load only with `weights_only=True`). **Weights not downloaded yet**: only the tokenizer and config (7.7 MB) |
| C2b | IndicBERT v2 variants | `IndicBERTv2-MLM-Sam-TLM` @ `bb783337…`, `-MLM-Back-TLM` @ `caab20f0…` | MIT | Same size. Try only if C2 is competitive |
| C3 | Laya (challenger, zero-shot) | `@receptron/laya` 0.2.0 + `receptron/laya-onnx` @ `d42786b…` (en). Multilingual: `convaiinnovations/laya` @ `246177e…` | MIT / Apache-2.0 | Already cached (3.5 GB). Shadow worker only (D-037) |
| C4 | Linear: TF-IDF word (1–2) + char_wb (2–5) n-grams, logistic regression (one-vs-rest for indicators) | — | scikit-learn BSD | < 0.5 GB, sub-millisecond |
| C5 | Structured anomaly model (context, part C) | — | — | See §5. Rules first; no model until real-shaped history exists |

The old 6-class NETRA-BEC v0.1/v0.2 checkpoints use the v1 label space. They are scored only as **legacy
references**, through the scenario mapping, and never retrained on v2 labels.

**Tokenizer check** (`reports/audit/tokenizer-indicbert-v2-vs-xlmr.json`, 318 draft bodies, no weights needed):

| Language | Tokens per word, IndicBERT v2 | Tokens per word, XLM-R | Unknown-token rate |
|---|---|---|---|
| en | 1.54 | 1.75 | 0 / 0 |
| hi-Latn | 1.91 | 2.05 | 0 / 0 |
| hi | 1.75 | 2.00 | 0 / 0 |

IndicBERT v2 is **cased** and splits all-caps words into many pieces ("URGENT" → 4 pieces). Homoglyph text will
fragment both tokenizers; the robustness tier measures this.

## 3. Design

- **Data:** `human_train` for training, `validation` for everything else. `synthetic_dev` only as an ablation
  (`synthetic_dev_weight` > 0), reported separately.
- **Matrix:** {C1, C2} × {multi-task, separate intent, separate indicators} × 3 seeds = 18 fine-tuning runs, plus C4
  (seconds) and C3 (inference only). Configs: `configs/netra-bec-v2-{multitask,separate-intent,separate-indicators}-{xlmr,indicbert}.json`.
- **Model selection:** best validation epoch by intent macro-F1 + indicator macro-F1. No look at the locked test.
- **Thresholds:**
  - Per-indicator thresholds and the high-risk threshold (max legitimate FPR 5%) are chosen **only on validation**
    with `metrics.choose_threshold`, then frozen and stored with the model.
  - Temperature scaling is fitted on validation.
- **Locked test:** one pre-registered run per frozen system, via `blind.load_blind_for_final_evaluation`. Nothing is
  tuned afterwards (AGENTS.md rule 17).

## 4. Metrics (`netra_gold/metrics.py`)

| Metric | Where |
|---|---|
| Macro-F1; per-class precision, recall, F1; confusion matrix | Intent, scenario |
| Per-label P/R/F1 and AP; micro and macro F1 | Indicators |
| Legitimate-message FPR, fraud FNR, precision at the frozen high-risk threshold, AUPRC | Case assessment (rules over A + B + C) and any risk score |
| Brier score, ECE (15 bins) | All probabilistic outputs, before and after temperature scaling |
| Slices by language, channel, scenario (n always shown; "indicative only" below 30) | All heads |
| Robustness: consistency with parent and accuracy per perturbation kind | `adversarial_challenge` tier |
| p50/p95 latency on CPU, peak RSS, model size on disk, ONNX parity | `netra_bec/benchmark.py` (extend to v2 heads) |
| 95% CIs by **group bootstrap** over lineage/template, only when n ≥ 30 and groups ≥ 10 | Headline metrics |

Model differences are reported as paired-bootstrap differences with CIs. "Better" means the CI excludes zero.

## 5. Structured anomaly model (part C): no invented data

- **Phase 1 (now):** deterministic checks only. `context_checks.py` is the reference; the Rust risk engine implements
  them in Day 3+. Output per anomaly is `present` / `absent` / `not_assessable`.
- **Phase 2 (after Vendor Intelligence exists):** per-vendor robust statistics on **NETRA's own synthetic tenants**
  first, then on the owner's real history only if OD-24 allows it:
  - amount: median/MAD robust z-score;
  - payment interval;
  - new-channel flag.
  - `payment_behaviour_deviation` = `present` when |z| > a threshold chosen on validation, and `not_assessable` when
    the vendor has fewer than 6 past payments.
- **Phase 3 (only with enough history):** isolation forest or gradient boosting over those features. Compared with
  Phase 2 on human-labelled cases. No synthetic "history" will be fabricated to make Phase 3 look trained.

## 6. Training policy and what has run

- **Done:**
  - Two smoke tests of `netra_bec/multitask.py`, on the XLM-R and IndicBERT v2 tokenizers.
  - A tiny random encoder (2 layers, hidden size 64), 2 steps on MPS, 16 draft records with *proposed* labels.
  - Finite losses; output shapes intent [8, 11] and indicators [8, 11].
  - Output in `artifacts/smoke-v2-*/smoke-NOT_EVIDENCE/run_meta.json`. **Not evidence.**
- **Refusals (verified):**
  - A non-smoke run exits with "no training records with human gold labels yet".
  - Training refuses `locked_test` records and `gold/blind/`.
- **Not done (on purpose):**
  - No full training run.
  - No IndicBERT v2 weight download (1.12 GB; 146 GB free, so it is feasible when needed).
  - No new score on the synthetic benchmark.

## 7. Compute budget (M2, 16 GB, MPS)

| Item | Estimate (from measured v0.x runs) |
|---|---|
| One base-model fine-tune on about 300 records × 5 epochs | ~2–3 min (v0.x: ~9 min for 1.9k rows × 4 epochs) |
| Full matrix (18 runs) | ~1 h |
| Laya inference on about 260 validation and test records | ~30 min (6–8.5 s per 10 questions) |
| Peak memory | ~6–8 GB for training at batch 8, max length 256 |

## 8. Decision rules (pre-registered; to be copied into EVALUATION_PROTOCOL.md once annotators are named)

A text model may move from **Evaluated** to **Human-reviewed** only if, on the locked test:
- intent macro-F1 ≥ 0.80;
- indicator micro-F1 ≥ 0.70;
- ECE ≤ 0.08 after temperature scaling;
- no language slice is more than 0.10 below the overall figure;
- homoglyph and zero-width consistency ≥ 0.90.

Even then, its signals stay advisory until **Adopted** (D-039). Case-level legitimate FPR is a property of the
rules + signals system and must be ≤ 5% at the frozen threshold before any signal influences a user-visible risk level.

## Status update (2026-11-29, D-041, D-044)

**Run, at the reduced budget the M2 allows** (`ML_AUDIT.md §6`):
- TF-IDF word / char / word+char;
- XLM-R shared multi-task;
- XLM-R and IndicBERT v2 separate message models;
- shared head retraining.

Selection used validation only, and TREC-07 was scored once.

**Not run yet:**
- shared IndicBERT v2, the next experiment;
- three seeds per configuration;
- full-data Task A training (only a 6,000-email subsample was used);
- the human-gold evaluation (still blocked on OD-23).

Laya remains a separate shadow challenger.
