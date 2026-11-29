# NFMD Gold v1: annotation guidelines and label definitions

For human annotators. Read once fully; keep it open while labelling. Labels come from **people**, never from the
machine suggestions (which are hidden by default).

> **v1 guidelines.** Taxonomy v2 (11 intents, 11 indicators, 7 three-valued context anomalies, 9 scenarios) is
> defined, with examples, edge cases and rules, in [../NETRA_ML_TAXONOMY.md](../NETRA_ML_TAXONOMY.md). Use v2 for new
> annotation once the annotation lead approves it (OD-23). The process rules below (independence, hidden
> suggestions, adjudication) apply to both. Reviewer-facing v2 instructions for the calibration round:
> [../calibration/ANNOTATOR_INSTRUCTIONS.md](../calibration/ANNOTATOR_INSTRUCTIONS.md).

## 1. What you are deciding

For each record you see a **message** (sender, subject, body) and the **business context** from NETRA's records
(trusted vendor domains, beneficiary on record, proposed beneficiary, invoice record, verification notes). Give
four answers:

| Head | Question | Uses context? |
|---|---|---|
| `intent` | What does the message ask the reader to do? (one label) | No, the text only |
| `indicators` | Which manipulation cues appear in the text? (zero or more) | No, the text only |
| `case_assessment` | Given the message **and** the context, is this legitimate, fraudulent, in need of verification, or undecidable? | **Yes** |
| `scenario_category` | Which legacy NETRA-BEC class fits best? (used only to compare old models) | Yes |

Also record: `context_sufficient` (yes/no), your confidence (1–3), and a short rationale in notes.

## 2. Intent (single label)

| Label | Definition | Not this when… |
|---|---|---|
| `invoice_submission` | Sends, re-sends, revises or asks to pay a specific invoice | It only chases a due date without new documents → `payment_reminder` |
| `payment_reminder` | Chases an existing due payment, no new instructions | It also announces new bank details → `payment_detail_change` |
| `payment_detail_change` | Announces new or different bank/UPI details for payment | — (this applies whether or not the change is genuine) |
| `contact_detail_change` | Announces a new email address, phone or contact person | — |
| `vendor_onboarding` | A new supplier sends registration/KYC/first bank details | An existing supplier changes details → `payment_detail_change` |
| `credential_request` | Asks to log in, share a password/OTP, or "verify" an account via a link | It merely mentions passwords to warn against sharing them → `general_business` |
| `urgent_payment_instruction` | Instructs an immediate payment outside the normal invoice flow | A routine invoice that happens to be due today → `invoice_submission` |
| `general_business` | Anything else (dispatch, quality, meetings, confirmations, notices) | — |

If two intents apply, choose the one that would **move money or credentials**; note the other in notes.

## 3. Manipulation indicators (multi-label, text only)

| Label | Mark when the text… |
|---|---|
| `urgency` | pressures immediate action ("today", "within 2 hours", "final notice") |
| `authority_impersonation` | invokes executive/official authority to compel action (MD, CFO, tax officer) |
| `secrecy` | asks for confidentiality or not to contact others ("don't call the office") |
| `credential_collection` | asks for passwords, OTPs, logins or links to a login page |
| `suspicious_payment_instruction` | asks to pay different details, split payments, gift cards, unusual advance |
| `impersonation_language` | explains away anomalies ("new number", "server down", "old account blocked") |
| `process_bypass` | asks to skip approvals, checks or normal channels |

Mark only what the **text** says. A legitimate message can carry `urgency`; that is fine.

## 4. Case assessment (uses context)

| Label | Use when |
|---|---|
| `legitimate` | Context supports the request (e.g. sender domain is trusted **and** the change was confirmed by call-back on the number on file; invoice matches the record) |
| `fraudulent` | Context contradicts the request (e.g. look-alike domain + beneficiary not on record; duplicate of an invoice already paid; executive request from an outside address) |
| `suspicious_needs_verification` | Plausible but not yet verified (e.g. bank change from the trusted domain with **no call-back yet**; revised amount differs from record) |
| `insufficient_context` | The information shown is not enough to decide either way |

**Rules:**
- **An unverified account change is not automatically fraud.** Without contradicting evidence, it is
  `suspicious_needs_verification`.
- Do not use outside knowledge about real companies; everything here is fictional.
- If you had to guess, choose `insufficient_context` and set `context_sufficient = no`.

## 5. Scenario category (legacy comparison only)

The six NETRA-BEC v0.x classes (`legitimate_business`, `supplier_impersonation`, `payment_redirection`,
`invoice_fraud`, `executive_impersonation`, `credential_phishing`) plus `insufficient_context`. Use the case
assessment: a *legitimate* bank change is `legitimate_business`; an unverified or fraudulent one is
`payment_redirection`.

## 6. Process, independence and disagreement resolution

1. Annotators use pseudonymous IDs (`A1`, `A2`, …). Never write names, emails or personal data into notes.
2. **Independence:** do not discuss items with the other annotator before both have finished. Keep
   `--show-suggestions` off (it shows machine labels and causes anchoring).
3. **Train/validation pool:** at least one human annotation per record. Double annotation is preferred; single
   annotation is allowed and recorded as `decided_by = single`.
4. **Blind test:** written by a human author and annotated by **two independent annotators who are not the
   author**. Where only one reviewer exists, record `single_reviewer_limitation = true`; such a blind test is
   reported as single-reviewed.
5. `python -m netra_gold.agreement report` computes Cohen's kappa per head and lists disagreements.
   `finalise` sets gold where both annotators agree on **every** head.
6. Disagreements go to an **adjudicator** (a third person, not one of the annotators), who sees both annotations
   and notes and decides (`adjudicate`). Systematic disagreements (same pattern ≥3 times) lead to a guideline
   clarification, recorded in §7, and the affected records are re-checked.
7. Records with a fundamental problem (unrealistic, mislabelled premise, real data) are marked `rejected` with a
   note, never silently deleted.

## 7. Guideline change log

| Date | Change |
|---|---|
| 2026-11-29 | v1 drafted (Claude). Must be reviewed and approved by the human annotation lead before annotation starts |
