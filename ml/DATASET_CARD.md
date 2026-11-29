# NETRA Financial Fraud Dataset: dataset card and labelling guide

| Field | Value |
|---|---|
| Name | NETRA Financial Fraud Dataset (synthetic) |
| Version | **0.1.0** (generator `netra_bec.synth` 0.1.0, seed `20261128`) |
| Status | Machine-generated, **not human-reviewed** (`review_status = unreviewed` on every record) |
| Purpose | Train and evaluate NETRA-BEC, a 6-class text classifier over text extracted from business communications |
| Location | Generated locally into `ml/data/netra-fraud-v0.1/` (git-ignored). Reproduce with `python -m netra_bec.synth --out data/netra-fraud-v0.1` |
| Licence of contents | Created for NETRA. All entities are fictional |

## What it is and is not

- **Synthetic only.** Every record comes from hand-written scenario templates with randomised fictional entities:
  companies, people, `.example` domains, banks, `TEST`-prefixed IFSC codes, account numbers and UPI handles.
  No real communications, customers or financial details.
- **No public datasets yet.** Public phishing/BEC corpora may be added only after their licences are checked and
  recorded here. None are included in v0.1.
- **Class balance is artificial.** It does **not** represent real-world fraud prevalence (real traffic is
  overwhelmingly legitimate).
- **Not production evidence.** Metrics on this dataset show the pipeline works and how well the model transfers to
  unseen *templates*. They are not real-world accuracy.

## Record schema (JSONL, one file per split)

| Field | Type | Meaning |
|---|---|---|
| `id` | string | Unique, e.g. `nfd-0.1.0-PAY-03-017` |
| `text` | string | The communication as text (email with `From:`/`Subject:` header, chat, SMS, or OCR output) |
| `label` | enum | One of the six labels below |
| `language` | enum | `en`, `hi` (Devanagari Hindi), `hi-Latn` (romanised Hindi / Hinglish) |
| `channel` | enum | `email`, `chat_message`, `sms`, `invoice_ocr`, `screenshot_ocr` (OCR channels include simulated OCR noise) |
| `scenario_id` | string | Template family, e.g. `PAY-03`. **The unit of splitting** |
| `split` | enum | `train`, `validation`, `test` |
| `source` | string | `synthetic` (later: `public:<dataset>`, `manual`) |
| `provenance` | object | `generator`, `generator_version`, `template_family`, `seed` |
| `review_status` | enum | `unreviewed`, `reviewed`, `rejected` (rejected records are skipped on load) |
| `dataset_version` | string | `0.1.0` |

`python -m netra_bec.dataset` validates every record against this schema.

## Labels (single-label, multiclass; resolves OD-19 for v0.1)

The label describes the **communication pattern**. It is **not** a verdict that the message is fraudulent. Whether
a request is genuine is decided by NETRA's deterministic checks against verified vendor records and by people. For
example, a genuine supplier announcing a real bank change is still labelled `payment_redirection`, and NETRA's
vendor-verification workflow handles it.

| Label | Definition | Typical cues |
|---|---|---|
| `legitimate_business` | Ordinary correspondence with no risky request | Invoices "as per records", payment confirmations with UTR, dispatch notes, ledger requests, benign IT notices |
| `supplier_impersonation` | Claims to be a known supplier; the main ask is **not** a payment-detail change (new contact channel, data harvesting, account-takeover groundwork) | "Send all future POs to this new email", "list of open invoices", "new account manager, call only me" |
| `payment_redirection` | The core request is to pay to **new or different** bank/UPI details | "Our account has changed", new A/c and IFSC, "pay on this UPI ID instead" |
| `invoice_fraud` | Fake, duplicate, altered, split or unordered invoices, without an account change | "Re-pay this invoice", revised higher amount, invoice with no PO, fake renewal/listing fees |
| `executive_impersonation` | Claims to be an internal executive demanding an urgent, confidential payment or gift cards and bypassing process | "I'm in a meeting, transfer now, keep it confidential", gift-card codes |
| `credential_phishing` | Tries to obtain logins, passwords or OTPs, usually through a link | Mailbox full, GST/KYC suspension, "share the OTP", "sign in to view the shared invoice" |

**Precedence** when several apply: `payment_redirection` > `executive_impersonation` > `invoice_fraud` >
`credential_phishing` > `supplier_impersonation` > `legitimate_business` (`netra_bec.labels.PRECEDENCE`).

**Hard negatives** inside `legitimate_business`: invoices that print bank details without asking for a change, IT
notices that mention passwords only to warn against sharing them, payment reminders, and suppliers writing from
free-mail addresses.

## Splits and leakage control

- 60 scenario families, 10 per label. Each family belongs to exactly **one** split: per label, 7 train, 1 validation,
  2 test. The test families are written to differ from training ones (e.g. SMS and screenshot channels for payment
  redirection).
- `python -m netra_bec.dataset` fails if any scenario appears in two splits. It also reports exact normalised
  duplicates (digits masked) and character 5-gram Jaccard similarity between each test record and its nearest
  training record. See `reports/netra-bec-v0.1/dataset_report.json`.
- v0.1 counts: train 1,855 · validation 180 · test 360. Validation is English-only; test is English plus Hinglish.
  Devanagari Hindi appears only in training, so **Hindi test performance is unmeasured**.

## Known weaknesses

- All templates have the same authors (no independent writers), so held-out families share style.
- Header cues (look-alike domains, free-mail senders) appear in fraud templates more often than in legitimate ones.
  The model may partly learn sender patterns rather than content.
- No human review yet. Any record found mislabelled should be marked `rejected` or corrected, and the version bumped.
- Simulated OCR noise is a crude approximation of real OCR output.

## Changing the dataset

Bump `DATASET_VERSION` and `GENERATOR_VERSION` in `synth.py` for any change. Never move a family between splits
without bumping the version. Record the dataset SHA-256 hashes (written to `training_meta.json`) with every model.

## NETRA-BEC 0.3 data (2026-11-29)

| Dataset | Origin | Labels | Licence | Location (git-ignored) |
|---|---|---|---|---|
| MeAJOR v2.0 | **Real public, anonymised** email (TREC 2005–07; TREC-05 ham comes from Enron mail) | Public binary label, mostly spam | CC BY 4.0, attribution in `netra_bec/v3/data_public.py` | `data/public/meajor-2.0/`, `data/netra-bec-v3/phishing/` |
| NFMD v2 drafts | Claude-written synthetic | Claude-proposed, unverified | Project-internal | `gold/drafts/nfmd-v2-drafts.jsonl` |
| `netra-aug-1.1` | Claude-written templates, deterministic fill | Generator specification | Project-internal | `data/netra-bec-v3/intent/` |

**Split rules:**
- MeAJOR is split by connected groups (text hash + pseudonymised sender), with TREC-07 held out as a whole source.
- Generated records are split by whole family.
- The 30 calibration drafts are never used for training.

**Usage limits:** none of this is human-reviewed. MeAJOR is never stored in the application database or shown as
NETRA customer data. Full detail: `ML_AUDIT.md §6.3`.
