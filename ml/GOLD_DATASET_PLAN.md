# NFMD Gold v1: dataset plan (taxonomy v2)

**Status: Proposed plan. No gold data has been collected. 0 human annotations exist.** The 318 records in
`gold/drafts/` are Claude-written drafts with *proposed* labels (`verified: false`).

## 1. Tiers (never mixed without recording origin)

| Tier | Contents | Labels | Use |
|---|---|---|---|
| `synthetic_dev` | Generator/LLM text (`netra_bec.synth`, Claude drafts) | Proposed only | Debugging, smoke tests, optional low-weight pre-training. **Never reported as evidence** |
| `human_train` | Reviewed records (any origin, recorded) | Human gold | Training |
| `validation` | Reviewed records from **disjoint groups** | Human gold | Model selection, early stopping, **all thresholds and calibration** |
| `locked_test` | **Human-written** records by authors who never saw the drafts, double-reviewed or adjudicated, sealed (`gold/blind/`) | Human gold | One final, pre-registered evaluation per model version. Never used for tuning |
| `adversarial_challenge` | Label-preserving perturbations (`netra_gold/perturb.py`) and human paraphrases/translations of `validation` or `locked_test` parents | Inherited from parent's **human** gold, or own review | Robustness. Reported separately |

Rules are enforced by `netra_gold/schema_v2.py`:
- gold tiers need human gold;
- `locked_test` must be human-written and double-reviewed;
- derived records need a `parent_id` and share the parent's `lineage_id`;
- proposed labels are always `verified: false`.

## 2. Composition targets (pool ≈ 400 reviewed + locked test ≈ 180)

| Dimension | Target |
|---|---|
| Languages | en 40% · hi-Latn (Hinglish, Latin script) 35% · hi (Devanagari) 25% |
| Channels | email 45% · chat_message (WhatsApp-style) 20% · sms 10% · invoice_ocr 15% · screenshot_ocr 10% |
| Case assessment | legitimate ≥ 40% (half of them **hard look-alikes**) · fraudulent 25% · suspicious_needs_verification 25% · insufficient_context ≥ 10% |
| Scenarios | every scenario ≥ 25 pool records and ≥ 12 locked-test records; ≥ 4 independent templates or authors per scenario |
| Context-anomaly coverage | each anomaly `present` ≥ 20 and `not_assessable` ≥ 10 times; ≥ 40 records **with payment history** so `payment_behaviour_deviation` becomes assessable |

**Difficult legitimate examples** (must exist in every tier):
- genuine bank changes verified by call-back;
- genuine urgent CFO requests with a reason;
- genuine IT password-reset notices;
- revised invoices with a stated reason;
- new suppliers going through procurement;
- vendors whose normal channel is UPI;
- informal Hinglish with typos.

**Ambiguity and insufficient context:**
- the same text under several contexts (the `BANKCHG-*` pattern);
- records with the vendor master missing;
- fragments ("ok send");
- unreadable OCR.

**OCR and screenshot text:**
- produced by running OCR (or NETRA-Vision) on rendered and photographed **fictional** invoices and chats;
- the raw OCR output is kept, with its errors, and the OCR engine and version are recorded in `origin.source`.

## 3. Metadata, provenance and licence (per record)

| Field | Content |
|---|---|
| `origin.kind` | `synthetic_template`, `llm_generated`, `human_written`, `paraphrase`, `translation`, `perturbation` (allowed). **`public_dataset`, `real_redacted`: rejected until OD-24** |
| `origin.source`, `licence`, `licence_verified` | Generator/version/seed or author; licence text; who verified it and how |
| `origin.parent_id` | Required for paraphrase/translation/perturbation |
| `author.type` | `human`, `claude_draft`, `synthetic_generator`, `llm_other`. Claude drafts edited by humans stay `claude_draft` |
| `groups.*` | `template_id`, `scenario_family`, `lineage_id`, `vendor_key`, `sender_domain`, `campaign_id`: the grouping used for leakage-free splits |
| Realistic metadata | Sender name and address, reply-to, subject, channel, and fictional Indian business context: GSTIN-shaped IDs with a `TEST` marker, `TEST` IFSC, last-4 account digits only, amounts in paise |

## 4. Annotation workflow (two reviews + adjudication)

1. **Staffing (OD-23):** at least 2 annotators (A1, A2), 1 adjudicator (A3) and 2 locked-test authors, all with
   pseudonymous IDs. Ideally one finance-operations person and one Hindi/Hinglish native speaker.
2. **Calibration round:**
   - 30 records labelled by all annotators, then discussed.
   - The guidelines are revised and the taxonomy is frozen.
   - Calibration records are excluded from the locked test.
3. **Independent labelling:**
   - Tooling: `annotation_io export` (CSV) or the offline page `gold/annotator/annotator.html`.
   - Proposed labels are hidden by default. If an annotator sees them, the import records `saw_proposed_labels`.
4. **Import and agreement:**
   - `annotation_io import` for each annotator, then `annotation_io agree`.
   - `agree` reports Cohen's kappa per head, per indicator and per anomaly; full agreement becomes gold.
   - Targets: κ ≥ 0.7 for intent and case, ≥ 0.6 per indicator. Below that, the definitions are revised and the
     batch is re-labelled.
5. **Adjudication:** `annotation_io adjudicate`. The adjudicator must not be one of the two annotators.
6. **Split:**
   - `split assign`, grouped by template, lineage, vendor, domain and campaign, with near-duplicate linking.
   - `split audit` must report `leakage_found: false`.
7. **Locked test:**
   - Written by the test authors from a scenario brief only, never from the drafts.
   - Double-reviewed, audited against the pool for leakage by the custodian, then sealed (`blind.py seal`).
8. **Anchoring check:** `annotation_io import` reports how often a human label is identical to the proposal. A high
   rate on records where the proposal was visible is a warning sign.

## 5. Public-dataset investigation (licences checked at the source, 2026-11-29)

| Dataset | Source checked | Licence (as found) | Content | Decision |
|---|---|---|---|---|
| UCI SMS Spam Collection (id 228) | archive.ics.uci.edu dataset page | **CC BY 4.0** (stated on the UCI page). The HF mirror `ucirvine/sms_spam` says "unknown" | 5,574 real UK/Singapore SMS, consumer spam vs ham | Licence permits reuse with attribution. But it is **real personal messages** and off-domain (no BEC, no India). Candidate only as an out-of-domain negative or robustness check **if the owner approves real data (OD-24)** |
| Enron Email Dataset | cs.cmu.edu/~enron | **No licence stated**; made public by FERC during its investigation | ~0.5M real corporate emails of named people | **Excluded**: no licence; real identities |
| `zefang-liu/phishing-email-dataset` (HF) | HF card | LGPL-3.0, claimed for a copy of a Kaggle upload | Mixed phishing emails of unclear upstream origin | **Excluded**: the redistributor's licence does not establish rights to the upstream emails |
| `kudzaiprichard/aura-phishing-email-corpus` (HF mirror of a Zenodo record) | HF card | CC BY 4.0 on the mirror | Byte-identical copies of Nazario, Enron and other corpora | **Excluded**: built from corpora whose rights are unclear (Enron, Nazario); real people |
| `CloveAI/india-spam-sms` (HF) | HF card | MIT tag; **no source or provenance described** | 20,010 SMS with labels | **Excluded**: rights and consent cannot be verified; likely real messages with numbers |
| BEC, Hinglish, Hindi SMS-fraud or UPI-fraud datasets | HF search for "business email compromise", "hinglish spam", "hindi sms spam", "upi fraud" | — | **None found** | Domain data must be written for NETRA |

**Conclusion:**
- No public dataset is admissible today. AGENTS.md requires synthetic data only, and every candidate holds real
  people's messages.
- The schema rejects `public_dataset` and `real_redacted` origins until the owner records **OD-24**, a real-data and
  licence policy.
- A paper or dataset description is not treated as permission.

## 6. Current inventory (honest)

Calibration batch `calibration/calib-01` (30 of these drafts; packets ready, 0 submissions). Gaps and the authoring
plan: [HUMAN_AUTHORING_WORKLIST.md](HUMAN_AUTHORING_WORKLIST.md); readiness: [TRAINING_READINESS.md](TRAINING_READINESS.md).


| File | Records | Labels | Tier |
|---|---|---|---|
| `gold/drafts/nfmd-gold-v1-drafts.jsonl` | 318 | v1 suggestions (machine) | unassigned |
| `gold/drafts/nfmd-v2-drafts.jsonl` | 318 (same texts) | v2 **proposed** (`verified: false`) | unassigned |
| `data/netra-fraud-v0.1`, `v0.2` | 2395 / 2585 | generator labels, old 6-class | would be `synthetic_dev` |
| Locked test | 0 | — | — |

Gaps against §2:
- no `sms`, `invoice_ocr` or `screenshot_ocr` records;
- no `payment_approval_request`, `urgent_payment_request`, `link_attachment_interaction` or `other_unknown`
  intents among the drafts;
- no `unusual_payment_channel` or `manipulated_invoice_details` cues;
- no `fake_vendor_onboarding` or `unusual_channel_payment` scenarios;
- one shared vendor pool (§3.3 of ML_AUDIT.md).

Human authors must fill these gaps; the drafts are not enough.
