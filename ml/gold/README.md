# NFMD Gold v1 (NETRA Financial Message Dataset, gold)

A **human-reviewed** dataset for evaluating NETRA's text models under the reformulated task (intent + manipulation
indicators from text; case assessment from text **plus** business context).

**Status (2026-11-29): process and tooling ready; no gold labels exist yet.**

| Item | Status |
|---|---|
| Label definitions, guidelines, disagreement procedure | Drafted by Claude; **to be approved by the human annotation lead** |
| Schema + validator (`netra_gold.schema`) | Implemented; 13 unit tests pass |
| Draft worklist `drafts/nfmd-gold-v1-drafts.jsonl` | 318 **Claude-generated drafts**, `review_status = draft`, 0 human annotations |
| Annotation CLI, agreement/kappa, adjudication | Implemented; smoke-tested on a scratch copy |
| Blind test | **Not started.** Must be written by humans (`blind/README.md`) |
| Evaluation harness (`netra_gold.evaluate_gold`) | Implemented; only dry-run on drafts so far (**not evidence**) |

> **Taxonomy v2 (Proposed, 2026-11-29).** The v1 workflow below stays valid for `nfmd-gold-v1-drafts.jsonl`. New
> annotation should use v2: `drafts/nfmd-v2-drafts.jsonl` (same 318 texts, *proposed* labels only),
> `netra_gold.annotation_io` (CSV/JSONL), the offline page `annotator/annotator.html`, and `netra_gold.split`.
> See [../GOLD_DATASET_PLAN.md](../GOLD_DATASET_PLAN.md) §4 and [../NETRA_ML_TAXONOMY.md](../NETRA_ML_TAXONOMY.md).
> The first human round is the calibration batch [../calibration/README.md](../calibration/README.md).

## Workflow

```sh
cd ml
# 1. Copy a batch of drafts into a work file (work files are git-tracked; no real data allowed)
mkdir -p gold/work && cp gold/drafts/nfmd-gold-v1-drafts.jsonl gold/work/pool.jsonl
# 2. Each annotator labels independently (pseudonymous IDs; suggestions hidden)
.venv/bin/python -m netra_gold.annotate --file gold/work/pool.jsonl --annotator A1
.venv/bin/python -m netra_gold.annotate --file gold/work/pool.jsonl --annotator A2
# 3. Agreement, gold by agreement, adjudication of the rest by a third person
.venv/bin/python -m netra_gold.agreement report     --file gold/work/pool.jsonl --out gold/work/agreement.json
.venv/bin/python -m netra_gold.agreement finalise   --file gold/work/pool.jsonl
.venv/bin/python -m netra_gold.agreement adjudicate --file gold/work/pool.jsonl --adjudicator A3
# 4. Annotators assign split = train/validation per scenario family; validate
.venv/bin/python -m netra_gold.schema gold/work/pool.jsonl
# 5. Blind test: humans author + double-review in gold/blind/ (git-ignored), then seal once
.venv/bin/python -m netra_gold.blind seal --file gold/blind/nfmd-gold-v1-blind.jsonl
# 6. Final evaluation (pre-registered protocol)
NETRA_BLIND_EVAL_CONFIRM=FINAL_EVALUATION_ONLY .venv/bin/python -m netra_gold.evaluate_gold \
    --pool gold/work/pool.jsonl --blind gold/blind/nfmd-gold-v1-blind.jsonl --out reports/gold-v1
```

Annotators may edit a draft's message or context to make it realistic. Record the edit in `provenance.edited_by`
(pseudonymous ID). Edited drafts remain `author.type = claude_draft`: they are **human-reviewed**, not
human-written.

Documents: [ANNOTATION_GUIDELINES.md](ANNOTATION_GUIDELINES.md) ·
[EVALUATION_PROTOCOL.md](EVALUATION_PROTOCOL.md) · [DATASET_CARD.md](DATASET_CARD.md) ·
[blind/README.md](blind/README.md)
