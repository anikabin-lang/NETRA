# Training readiness checklist (NETRA-BEC v2)

**Status 2026-11-29: NOT READY. No human-reviewed labels exist.** No training run of any kind is allowed until every
item in sections 1–3 is ticked. Smoke tests of the code are not training. Experiment design:
[EXPERIMENT_PLAN.md](EXPERIMENT_PLAN.md).

## 0. Human decisions (blocking)

- [ ] OD-23: reviewers, adjudicator and locked-test authors registered (pseudonymous IDs)
- [ ] P-017: taxonomy v2 approved, with decisions on T1–T11 (`calibration/TAXONOMY_APPROVAL.md`)
- [ ] OD-24: real or public data policy (until then: synthetic only)
- [ ] Calibration `calib-01` completed:
  - [ ] two reviews and adjudication;
  - [ ] guidelines revised from the quality report;
  - [ ] taxonomy frozen (v2 or v2.1).

## 1. Human-reviewed training data (`human_train`)

- [ ] Each record has ≥ 1 human annotation, **preferably two plus adjudication**. Single-review gold is marked
      `decided_by = single` and reported separately.
- [ ] Minimum counts met (`python -m netra_gold.gaps --pool <pool>` → `below_minimum` empty):
  - ≥ 40 per intent;
  - ≥ 30 positives per indicator;
  - ≥ 25 per scenario;
  - ≥ 80 per language;
  - ≥ 40 per channel.
- [ ] Vendor and template diversity: ≥ 30 vendors, ≤ 5% of a tier per vendor, ≥ 4 templates or authors per scenario.
- [ ] Origins recorded for every record (`origin.kind`). Claude drafts stay `llm_generated` even after human review.
- [ ] `synthetic_dev` text is used only as a separate, labelled ablation.

## 2. Validation data (`validation`)

- [ ] Produced by `split assign` over template, lineage, vendor, domain and campaign, plus near-duplicates.
- [ ] `split audit` reports `leakage_found: false`.
- [ ] Every intent, scenario, language and channel present, with n shown (≥ 10 per intent recommended).
- [ ] Used for model selection, thresholds and temperature scaling only. Thresholds are frozen with the model.

## 3. Locked blind test (`locked_test`)

- [ ] Human-written from scenario briefs by authors who did not write or see pool records.
- [ ] Double-reviewed or adjudicated; sealed (`blind.py seal`); leakage-audited against the pool by the custodian.
- [ ] About 180 records, ≥ 12 per scenario, every channel and language.
- [ ] Pre-registered protocol and promotion criteria copied into `gold/EVALUATION_PROTOCOL.md`. One run per frozen system.
- [ ] Never read during development (AGENTS.md rule 17).

## 4. Adversarial challenge (`adversarial_challenge`)

- [ ] Character-level variants of **validation and locked-test parents** (`perturb.py`: homoglyph, zero-width,
      spacing, case, digit spacing). Gold is inherited only from human gold.
- [ ] Human paraphrases and translations (`origin.kind = paraphrase / translation`, `parent_id`), reviewed.
- [ ] Reported separately as robustness (consistency with the parent), never mixed into headline metrics.

## 5. Are the 318 drafts enough after annotation?

**No, not for any real model experiment.** Even with perfect human labels:

| Limitation | Evidence | Consequence |
|---|---|---|
| 4 intents, 3 indicators and 2 scenarios have **zero** examples | `coverage-gaps-v2.json` | Those classes cannot be learned or evaluated |
| 3 intents and 3 indicators are below the minimum | same | Unstable per-class estimates |
| Only 16 templates | `templates_distinct: 16` | With template grouping, at most 13 independent components (ML_AUDIT §3.3). A leakage-free validation split has no examples of most scenarios |
| 8 vendors reused across all scenarios | `vendors.distinct: 8` | A vendor-disjoint split is impossible (296/318 in one component) |
| email + chat only | channels | No evidence for SMS, invoice OCR or screenshots |
| One author (Claude) | `origin.kind: llm_generated` | Style overfitting; results won't transfer to human-written text |

**Allowed as a pilot only, after annotation:**
- leave-one-family-out cross-validation of TF-IDF on the 7 represented intents;
- purpose: check that the labels are learnable and the pipeline works.
- Reported as **not evidence of performance**.

Full experiments wait for the worklist ([HUMAN_AUTHORING_WORKLIST.md](HUMAN_AUTHORING_WORKLIST.md)): about 400–450
new pool records plus the locked test.

## 6. Experiments to run once 1–4 are ticked (from EXPERIMENT_PLAN.md)

| Comparison | Systems |
|---|---|
| Baseline | TF-IDF word (1–2) + char_wb (2–5) n-grams, logistic regression (one-vs-rest for indicators) |
| Encoders | XLM-R base (`FacebookAI/xlm-roberta-base`) vs IndicBERT v2 (`ai4bharat/IndicBERTv2-MLM-only`, MIT, pinned) |
| Architecture | Shared multi-task (intent + indicators) vs separate intent and indicator models (`configs/netra-bec-v2-*.json`) |
| Challenger | Laya zero-shot, run through the shadow worker or its evaluator, **separately**. Never trained into NETRA, never authoritative |
| 3 seeds each; metrics, slices, grouped CIs, robustness | `netra_gold/metrics.py` |

**Context separation (unchanged, D-036):**
- Text models predict intent and indicators only.
- Context anomalies come from deterministic checks against trusted business records.
- Case assessment comes from rules over A + B + C.
- No model is asked whether a payment-detail change is fraudulent without trusted context. A model's output never
  approves a payment or marks details as verified.

## 7. Already in place (verified 2026-11-29)

- Schema, provenance and tier validation; group split and leakage audit; metrics; perturbations.
- Calibration workflow and offline annotator (browser E2E 35/35).
- Training code: smoke-tested only; it refuses to train without human gold and refuses locked-test data.
- Blind gate.
