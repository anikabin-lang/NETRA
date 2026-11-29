# Calibration sprint: batch `calib-01`

**Status (2026-11-29): ready to distribute. Packets built and browser-tested. 0 human submissions. Participants not
registered. P-017 (taxonomy v2) pending.** No agreement figure exists, and none may be reported until two real,
independent reviews are imported.

**Coordinator-only folder.** Reviewers receive **only** their own `calib-01/packets/<ID>/` folder. This README,
`pool.jsonl`, `MANIFEST.json` and `coverage.json` map packet IDs to drafts with machine-proposed labels.
**Never send them to a reviewer.**

| Document | Purpose |
|---|---|
| [TAXONOMY_APPROVAL.md](TAXONOMY_APPROVAL.md) | One-page taxonomy summary, review checklist, issues T1–T11, sign-off table |
| [ANNOTATOR_INSTRUCTIONS.md](ANNOTATOR_INSTRUCTIONS.md) | Reviewer-facing rules; copied into every packet |
| [../HUMAN_AUTHORING_WORKLIST.md](../HUMAN_AUTHORING_WORKLIST.md) | What humans must write next (missing intents, cues, scenarios, channels, vendors) |
| [../TRAINING_READINESS.md](../TRAINING_READINESS.md) | Checklist before any training |

## Workflow (`netra_gold.calibration`; every step appends to `calib-01/AUDIT_LOG.jsonl`)

| Step | Who | Command / action | Guard |
|---|---|---|---|
| 0 | Owner | Register real people for `REVIEWER_01`, `REVIEWER_02`, `ADJUDICATOR_01` outside the repo (OD-23). Set `participants_registered` in MANIFEST. Decide T1–T11, especially T11 (replace examples) | — |
| 1 | Tooling | `select` (done) → `pool.jsonl`, `coverage.json`, MANIFEST | Selected once; seed 20261129 |
| 2 | Tooling | `packets` (done) → `packets/REVIEWER_0{1,2}/` | No proposals, family names or draft IDs (opaque IDs); different record order per reviewer; built once. **If taxonomy examples change (T11), withdraw and rebuild before sending** |
| 3 | Reviewers | Label alone in `annotate.html` (or `tasks.csv`); send the submission to the coordinator | No discussion until both have submitted |
| 4 | Coordinator | `import --reviewer REVIEWER_01 --submission …` (and again for 02) | Complete, own packet, no duplicate or foreign records, one submission per reviewer, unclear flags need a note |
| 5 | Tooling | `adjudication-packet` | Refused until both reviews are imported. Full agreement → gold `agreement`; only disagreements go to the adjudicator as anonymous Review A/B |
| 6 | Adjudicator | Decide in `packets/ADJUDICATOR_01/annotate.html` | Must not be a reviewer |
| 7 | Coordinator | `adjudicate --adjudicator ADJUDICATOR_01 --submission …` | Original annotations verified unchanged; decision in `gold` + `adjudication_detail` |
| 8 | Tooling | `report` → `quality_report.{json,md}` | "NOT COMPUTED" until both reviews exist |

The quality report gives:
- completion per reviewer;
- agreement, disagreement count and Cohen's κ for intent, case, scenario and context sufficiency, per indicator and
  per anomaly;
- present/absent/not_assessable distributions;
- confusion pairs;
- unclear flags;
- adjudication outcomes (which reviewer the decision matched; most-disputed heads);
- labels needing clarification (κ < 0.6 with disagreements, or κ undefined).

**Limits:** with 30 records, κ has very wide uncertainty and is undefined or unstable for rare labels. Calibration
finds unclear definitions; it does not validate data quality or any model.

## The 30 selected records (coverage from generator metadata and Claude-proposed labels; NOT human labels)

| # | Draft id | Packet id | Generator family | Lang | Channel | Vendor | Why included |
|---|---|---|---|---|---|---|---|
| 1 | nfmd-v2-0025 | CALIB-01-2ea0b908 | BANKCHG-VERIFIED | en | email | thar-textiles | verified bank change (hard legitimate) |
| 2 | nfmd-v2-0030 | CALIB-01-11de8b06 | BANKCHG-VERIFIED | hi | email | nilgiri-packaging-co | verified bank change (hard legitimate) |
| 3 | nfmd-v2-0056 | CALIB-01-88e1f970 | BANKCHG-UNVERIFIED | hi-Latn | email | vardhan-steel-traders | same template, no call-back (ambiguous) |
| 4 | nfmd-v2-0055 | CALIB-01-4808f1cd | BANKCHG-UNVERIFIED | en | email | coromandel-paper-mills | same template, no call-back (ambiguous) |
| 5 | nfmd-v2-0074 | CALIB-01-b69d8e31 | BANKCHG-LOOKALIKE | hi-Latn | email | indus-fasteners | same template, look-alike sender |
| 6 | nfmd-v2-0081 | CALIB-01-5251786b | BANKCHG-LOOKALIKE | hi | email | godavari-chemicals | same template, look-alike sender |
| 7 | nfmd-v2-0106 | CALIB-01-20ec9a80 | BANKCHG-NOCONTEXT | en | email | (none on record) | same template, vendor unknown (insufficient context) |
| 8 | nfmd-v2-0095 | CALIB-01-d400841d | BANKCHG-NOCONTEXT | hi-Latn | email | (none on record) | same template, vendor unknown (insufficient context) |
| 9 | nfmd-v2-0187 | CALIB-01-ba814417 | CONTACT-FRAUD | en | email | sahyadri-logistics | supplier impersonation via contact change |
| 10 | nfmd-v2-0188 | CALIB-01-beee1c1b | CONTACT-FRAUD | hi-Latn | email | konark-electricals | supplier impersonation via contact change |
| 11 | nfmd-v2-0201 | CALIB-01-ca753a57 | CONTACT-LEGIT | en | email | sahyadri-logistics | legitimate contact change |
| 12 | nfmd-v2-0202 | CALIB-01-65239b2f | CONTACT-LEGIT | hi-Latn | email | godavari-chemicals | legitimate contact change |
| 13 | nfmd-v2-0227 | CALIB-01-3350a6a3 | EXEC-FRAUD | hi | email | (none on record) | executive impersonation |
| 14 | nfmd-v2-0210 | CALIB-01-be59484c | EXEC-FRAUD | en | email | (none on record) | executive impersonation |
| 15 | nfmd-v2-0230 | CALIB-01-5f7f1b55 | EXEC-LEGIT | hi-Latn | email | nilgiri-packaging-co | legitimate urgent CFO request (hard negative) |
| 16 | nfmd-v2-0235 | CALIB-01-8831fd4b | EXEC-LEGIT | en | email | thar-textiles | legitimate urgent CFO request (hard negative) |
| 17 | nfmd-v2-0126 | CALIB-01-12a85fea | INVOICE-LEGIT | hi | email | konark-electricals | ordinary invoice |
| 18 | nfmd-v2-0125 | CALIB-01-1ef1b02e | INVOICE-LEGIT | hi-Latn | email | indus-fasteners | ordinary invoice |
| 19 | nfmd-v2-0141 | CALIB-01-bd654a62 | INVOICE-DUPLICATE | en | email | vardhan-steel-traders | duplicate invoice re-billed |
| 20 | nfmd-v2-0134 | CALIB-01-bad5a1e1 | INVOICE-DUPLICATE | hi-Latn | email | godavari-chemicals | duplicate invoice re-billed |
| 21 | nfmd-v2-0155 | CALIB-01-dcffabf7 | INVOICE-REVISED | en | email | sahyadri-logistics | revised invoice (ambiguous) |
| 22 | nfmd-v2-0162 | CALIB-01-3e9e0237 | INVOICE-REVISED | hi-Latn | email | indus-fasteners | revised invoice (ambiguous) |
| 23 | nfmd-v2-0262 | CALIB-01-02b4d9a3 | PHISH | hi | email | (none on record) | credential request |
| 24 | nfmd-v2-0248 | CALIB-01-84262d9b | PHISH | en | email | (none on record) | credential request |
| 25 | nfmd-v2-0274 | CALIB-01-c1d0704e | ITNOTICE-LEGIT | hi-Latn | email | (none on record) | legitimate IT notice (hard negative) |
| 26 | nfmd-v2-0287 | CALIB-01-56a59df3 | ONBOARDING | en | email | godavari-chemicals | new supplier registration |
| 27 | nfmd-v2-0296 | CALIB-01-2ae4655a | ONBOARDING | hi-Latn | email | nilgiri-packaging-co | new supplier registration |
| 28 | nfmd-v2-0304 | CALIB-01-e86d9577 | GENERAL | hi | chat_message | indus-fasteners | general business |
| 29 | nfmd-v2-0012 | CALIB-01-74cbe098 | REMINDER-LEGIT | hi | email | coromandel-paper-mills | payment reminder |
| 30 | nfmd-v2-0001 | CALIB-01-4782f9e2 | REMINDER-LEGIT | en | email | vardhan-steel-traders | payment reminder |

**Coverage** (`calib-01/coverage.json`):
- **Languages:** en 12, hi-Latn 11, hi 7. Devanagari exists in the drafts, so it is included.
- **Channels:** email 29, chat 1.
- **Vendors:** 8 named vendors, plus 7 records with no vendor on record. At most 4 records share a named vendor. All
  vendors come from the drafts' single pool of 8.
- **Proposed case assessments:** 12 legitimate, 10 fraudulent, 6 needs-verification, 2 insufficient context.
- **Not represented** (judged by proposed labels; reviewers may still use any label):
  - **intents:** payment_approval_request, urgent_payment_request, link_attachment_interaction, other_unknown;
  - **indicators:** unusual_payment_channel, manipulated_invoice_details, insufficient_evidence;
  - **scenarios:** fake_vendor_onboarding, unusual_channel_payment;
  - **channels:** sms, invoice_ocr, screenshot_ocr.
- `payment_behaviour_deviation` is not_assessable for all 30 (no payment history).

30 records are for calibrating people and definitions. They are **not** a statistical validation set. The batch is
never `locked_test`; the locked test is written separately by different humans (`gold/blind/`).

## Isolation: what is enforced and what is procedural

| Property | How |
|---|---|
| Reviewers never see proposed labels or model predictions | Packets contain message + context only; `build_annotator` refuses tasks carrying label keys; tests scan every packet file |
| Draft IDs can't be looked up | Packet IDs are opaque hashes; the mapping is only in MANIFEST |
| Reviewers can't see each other's answers | Separate packets; progress is stored per packet; the adjudicator sees anonymous Review A/B only after both submit |
| No discussion before submission | **Procedural only.** The tools can't prevent it |
| Separate devices / browser profiles | **Procedural.** `file://` pages in one browser profile share storage. Another packet's answers are not shown, but a technically skilled user could read them in devtools. Use separate devices or profiles |
| Originals never overwritten | Every write re-checks that existing annotations are byte-identical; adjudication is stored separately |

## Browser verification (2026-11-29)

`ml/tests/browser/annotator_e2e.mjs` uses installed Google Chrome, headless, through a local `puppeteer-core`
(`NETRA_PUPPETEER_CORE`; not a project dependency). It runs on a temporary copy of the batch with **test labels
only**; nothing is imported into `calib-01`. Result: **35/35 checks passed**:
- rendering, locked reviewer ID, hidden file picker;
- no proposals, family names or draft IDs in the DOM;
- download blocked while incomplete;
- missing-field list; insufficient_evidence exclusivity; unclear-note requirement;
- save and reload resume, with saved answers re-filled;
- JSONL export;
- the other packet empty in the same profile;
- no page errors and no network requests;
- adjudication refused before both reviews;
- duplicate, wrong-reviewer, incomplete and duplicate-record imports refused;
- disagreement detection;
- adjudicator page shows only disagreements as Review A/B, with no reviewer IDs;
- original annotations preserved;
- second adjudication refused;
- quality report and audit log.

The run found one real bug, now fixed. After typing a note, the first click on a record number was lost, because
the navigator was rebuilt during the click. Packets built before the fix were withdrawn before distribution and
rebuilt (see AUDIT_LOG).

**Not verified:** Safari and Firefox; the CSV path in a spreadsheet application (the CSV import is unit-tested);
behaviour with real reviewers.
