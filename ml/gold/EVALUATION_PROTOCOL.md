# NFMD Gold v1: blind evaluation protocol (pre-registered)

Written **before** any gold data exists, so results cannot shape the protocol. Changes after the blind test is
sealed must be recorded in §8 with a reason, and reported with the results.

## 1. Splits

| Split | Source | Used for | Who may read it |
|---|---|---|---|
| `train` | Reviewed drafts and human-written records | Fitting models | Anyone |
| `validation` | Reviewed records from **held-out scenario families** | Model, feature, threshold and prompt selection | Anyone |
| `blind_test` | **Human-written** records, double-reviewed, from scenario families **and authors** absent from train/validation | One final evaluation per pre-registered round | Nobody before final evaluation (see §3) |

Split by scenario family, author and template origin. Near-duplicates (normalised text, digits masked; char-5-gram
Jaccard ≥ 0.6 to any train/validation record) are not allowed in the blind test.

## 2. Targets

- Train + validation pool: 300–400 reviewed records (the Claude draft worklist has 318, all still **unreviewed**).
- Blind test: 120–180 human-written records. Rough mix (adjust when authoring): about 50% legitimate (including
  legitimate bank and contact changes), 25% fraudulent, 15% suspicious-needs-verification, 10% insufficient-context.
  Languages: at least 30% Hinglish and 20% Hindi (Devanagari).
- The blind mix is **legitimate-heavy on purpose**: false alarms on legitimate business mail are the main known
  weakness.

## 3. Isolation rules

1. Blind data files live in `ml/gold/blind/` and are **git-ignored**. Only `MANIFEST.json` (hash and counts) and
   `ACCESS_LOG.jsonl` are committed.
2. `python -m netra_gold.blind seal` is run once, when annotation and adjudication are finished.
3. Reads go only through `load_blind_for_final_evaluation`. It needs `NETRA_BLIND_EVAL_CONFIRM=FINAL_EVALUATION_ONLY`,
   verifies the seal, and logs who, when, what for and which systems.
4. Training, selection and tuning code calls `assert_not_blind`, which rejects `blind_test` records.
5. **Coding agents (including Claude Code) must not open, summarise or sample blind-test files**, and must not
   design prompts, rules or thresholds after seeing blind results (AGENTS.md).
6. After a final evaluation the blind test is "spent" for any system tuned since. A new round needs a new blind set
   (v2), or a pre-registered re-use with that limitation reported.

## 4. Systems (identical eligible records for all)

TF-IDF baselines (char, word, char+word × logistic regression; selection on validation) · NETRA-BEC v0.1 (legacy
scenario head) · any new XLM-R candidate (only if trained on reviewed data, D-035) · Laya English via the shadow
worker (intent and indicators) · Laya multilingual where valid (Python reference) · NETRA-Vision only on visual
extraction items. The **end-to-end NETRA case assessment** (Rust rules + context) is evaluated once the rules exist.

## 5. Metrics

Per head: macro-F1, per-class precision/recall, confusion matrix, expected calibration error (ECE) where
probabilities exist, and per-language results (en / hi-Latn / hi). For the case assessment, the **warning view**
(warning = fraudulent or suspicious_needs_verification):
- legitimate-message false-warning rate;
- fraud missed rate;
- warning precision and warning recall, as a precision–recall curve with the operating point chosen on validation.

Also latency (p50/p95) and peak memory on the reference Mac. 95% Wilson intervals for proportions. Paired
comparisons use McNemar's test.

## 6. Promotion criteria (Evaluated → Human-reviewed → Independently validated → Adopted)

A model may be proposed for adoption **as a bounded signal** only if, on the sealed blind test:
1. it beats the best TF-IDF baseline on its head by a margin whose 95% interval excludes zero;
2. the legitimate false-warning rate of the end-to-end assessment does not get worse when its signal is added;
3. no language slice is worse than the baseline by more than 10 points of macro-F1;
4. calibration error is ≤ 0.10, or the signal is used rank-only;
5. the decision is recorded in docs/DECISIONS.md.

## 7. Reporting

Every report states: dataset version, review status counts, blind manifest hash, systems and versions, and the
access-log entry. Results on drafts or synthetic data are labelled "synthetic / draft — not evidence".

## 8. Protocol change log

| Date | Change | Reason |
|---|---|---|
| 2026-11-29 | v1 written before any gold data exists | — |
