# Model card: NETRA-BEC 0.3.2

**Status: Trained and Evaluated (backend registry `Evaluated`, D-041). Not human-reviewed, not independently
validated, not adopted, not production-ready.** Output is advisory and never authoritative.

## What it is

A multilingual transformer encoder (`FacebookAI/xlm-roberta-base` @ `e73636d4f797dec63c3081bb6ed5c7b0bb3f2089`,
MIT), fine-tuned by NETRA on an Apple M2 (MPS). The encoder is shared, with three task-specific heads (mean pooling):

| Head | Output | Trained on | Label source |
|---|---|---|---|
| Phishing (Task A) | benign / phishing (softmax) | 6,000 stratified emails from MeAJOR v2.0 train split (TREC-05/06) | Public dataset labels (MeAJOR) |
| Intent (Task B) | 11 taxonomy-v2 intents (softmax) | 423 records: 288 Claude drafts + 135 deterministic generated records (`netra-aug-1.1`) | Claude-proposed labels (unverified) and generator specifications |
| Indicators (Task C) | 11 taxonomy-v2 manipulation indicators (independent sigmoids) | same 423 records | same |

Losses are masked per task: public emails train only the phishing head, NETRA records only the intent and
indicator heads. No record gets a fabricated label for a task it doesn't have.

**Not a head:** business-context anomalies and case assessment. They need verified vendor and payment records
and belong to the deterministic Rust risk engine (D-036).

## Training history (exact)

1. **Epoch 1** (original run `netra-bec-0.3-xlmr-shared`, batch 8 × accumulation 2, max length 256/192):
   - 6,000 stratified MeAJOR train emails plus 423 × 4 repeats of NETRA records (labels `netra-aug-1.0`).
   - The run was killed by Claude Code's memory guard right after epoch-1 validation (MPS driver memory about
     12 GB).
   - Checkpoint sha256 `5760b8b2…11cb3d`, kept read-only. Configuration recovered from the config file and log;
     validation re-run diagnostically.
2. **r2** (`netra-bec-0.3.1-xlmr-shared-r2`):
   - Initialised from the epoch-1 weights with a **fresh optimizer** (the old optimizer state was never saved).
   - One more epoch on the same subsample.
   - Batch 4 × accumulation 4, fixed padding to 192/160 tokens. Peak MPS driver memory 6.5 GB; 11.3 minutes.
3. **r3** (`netra-bec-0.3.2-xlmr-shared-r3`, released as 0.3.2):
   - Encoder and phishing head frozen.
   - Intent and indicator heads retrained on corrected labels `netra-aug-1.1` (two generated families relabelled
     by taxonomy precedence).
   - Best of 4 epochs chosen on validation (epoch 1).

## Intended use

- Advisory signals in NETRA's "Message check":
  - what a message asks for;
  - which manipulation cues it contains;
  - whether it resembles generic phishing or spam.
- Always shown next to (future) verified vendor facts and rule-based findings, never in place of them.

## Out of scope

- Approving, blocking or verifying payments or vendor changes.
- Deciding whether a bank-detail change is legitimate.
- Treating any score as a fraud probability.
- Any use on real customer data without a recorded decision.

## Data provenance

- **MeAJOR v2.0:**
  - Cardoso, F., Vitorino, J., Mendes, P., Maia, E., Praça, I. *MeAJOR: Merged email Assets from Joint Open-source
    Repositories*, Zenodo 2026, doi:10.5281/zenodo.18471483, **CC BY 4.0**.
  - Anonymised with entity tokens; MD5 verified.
  - The file contains only TREC-05/06/07 rows, despite the record description. Label 1 is mostly TREC **spam**.
  - TREC-05 ham comes from Enron mail.
- **NETRA drafts and generated records:** Claude-written, synthetic, **never human-reviewed, never authentic**.
  Full composition: `dataset_manifest.json`.

## Evaluation

See `evaluation.json` / `evaluation_full.json` and ml/ML_AUDIT.md §6. Results are reported separately for:
- public in-source test;
- public source-held-out test (TREC-07);
- synthetic unseen-family test;
- Claude calibration drafts.

None of these is a human-reviewed blind benchmark.

## Known limitations

- The phishing head is trained on 2005–2007 English-dominated spam corpora. It has seen **no Hindi or Hinglish**,
  no Indian payment context, and no BEC-specific labels.
- The intent and indicator heads learn from templated, single-author synthetic text. Template-seen scores are
  near-perfect; scores on unseen families are much lower. Expect errors on real messages.
- Thresholds are chosen on validation sets that come from the same sources as training. Scores are not calibrated
  probabilities.
- Preprocessing quirk (`netra-text-1`): the amount rule has no leading word boundary. It is applied identically in
  training and inference.
