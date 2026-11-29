# Taxonomy v2: approval sheet

**P-017 status: PENDING. Not approved.** Only the project owner (or the annotation lead the owner nominates, OD-23)
can approve it, by filling in the sign-off table at the end. Claude reviewed it on 2026-11-29 and has **not** changed
the taxonomy. The issues below are recommendations.

Full definitions, examples and edge cases: [../NETRA_ML_TAXONOMY.md](../NETRA_ML_TAXONOMY.md). Vocabulary:
[../netra_gold/taxonomy_v2.json](../netra_gold/taxonomy_v2.json).

## 1. What is being approved (one page)

| Part | Labels | How it is labelled | Who decides in the product |
|---|---|---|---|
| A. Intent | 11, **exactly one** per message | From the message text and visible headers only | Text model |
| B. Manipulation indicators | 11, **zero or more** per message; `insufficient_evidence` is exclusive | From the message text and visible headers only. Cues, not verdicts | Text model |
| C. Context anomalies | 7, each **present / absent / not_assessable** | From the business context shown with the message | Deterministic Rust checks, never a text model |
| Case assessment | legitimate / fraudulent / suspicious_needs_verification / insufficient_context | Text + context | Rules over A + B + C, evaluated against human labels |
| Scenario | 9 | Text + context | Humans only (coverage and reporting) |

## 2. Review checklist

| Requirement | Result | Evidence |
|---|---|---|
| Every label has a precise definition | **Mostly.** Ten labels need sharper wording (§3) | NETRA_ML_TAXONOMY.md tables |
| Positive and negative examples are understandable | Yes for A and B (one example + one "not this" each). C has edge cases, but no worked positive/negative pair per anomaly | §A, §B, §C |
| `not_assessable` is correctly defined | **Partly.** "Required records missing" is defined. "The message makes no request the anomaly concerns" (not applicable) is **not** (issue T1) | §C |
| Intent handled consistently | Precedence rule exists. Two edge cases are unresolved (T5, T6) | §A rules |
| Multiple indicators can coexist | Yes; only `insufficient_evidence` is exclusive (schema-enforced) | `schema_v2.py` |
| Anomalies depend on available business evidence | Yes in definition. **The reference check for `vendor_record_mismatch` is wrong** (T2) | `context_checks.py`, `reports/audit/coverage-gaps-v2.json` |
| Unverified beneficiary changes are not automatically fraud | Yes for case assessment. **But the scenario rule contradicts it** (T3) | §Case assessment |
| Identical text can have different business outcomes | Yes: indicators follow text, case follows context. The `BANKCHG-*` drafts reuse one template under four contexts | ML_AUDIT §3.4 |

## 3. Issues and recommended clarifications

| # | Issue (found how) | Recommendation |
|---|---|---|
| **T1** | `not_assessable` vs "not applicable". A dispatch notice proposes no beneficiary: is `unknown_beneficiary` absent or not_assessable? The reference check says absent when a record exists and not_assessable when it doesn't. Reviewers will split | Add the rule: **if the message makes no request the anomaly concerns, mark `absent`**. Use `not_assessable` only when the request exists but the records needed to check it are missing |
| **T2** | `vendor_record_mismatch` reference check is wrong. It compares the sender display name with the vendor's contact name. Among the 318 drafts it flags all 16 legitimate contact changes (display name is the company) and 15 of 16 legitimate CFO requests (internal sender, not a vendor), but none of the 22 fraudulent contact changes | Define the anomaly over **structured identifiers only** (vendor GSTIN/PAN, registered phone, registered contact) and **only for messages claiming to come from a vendor**. Internal senders → `not_assessable` until an employee directory exists. Fix `context_checks.py` after approval; until then the proposed values for this anomaly are unreliable (reviewers never see them) |
| **T3** | Scenario vs case conflict. Drafts propose `payment_redirection` for unverified bank changes (case `suspicious_needs_verification`) and `invoice_fraud` for revised invoices. Onboarding gets `legitimate_business` with the same case. An attack scenario on an unverified case implies fraud | Choose one rule. **Recommended:** scenario = the pattern the message *would* be if malicious, and is set for every non-legitimate case. Or add the value `unconfirmed_change`. Write the chosen rule into §Scenarios |
| **T4** | `artificial_urgency` says "unjustified". Legitimate CFO drafts give a reason ("consignment held at the port") yet were proposed with the cue. Deciding justification is subjective and partly needs context | **Recommended:** rename the meaning to "explicit time pressure" (mark whenever present). Let case assessment judge whether it is justified. Keeps B text-only |
| **T5** | Intent precedence vs `invoice_submission`. "Invoice attached, please pay today" → urgent_payment_request by precedence. Many reviewers will pick invoice_submission | Add this exact example to §A rules: **an invoice with a same-day demand is `urgent_payment_request`** (or reverse the order). Either way, state it |
| **T6** | Contact-detail changes fold into `general_business_communication`. A new email or phone for a supplier is a classic BEC precursor, and the signal is lost | Consider a 12th intent `contact_detail_change` (P-017 amendment), or a rule that contact changes affecting payment communication count as `supplier_bank_detail_change`. Owner decision |
| T7 | `supplier_impersonation` / `executive_impersonation` say "claims to be a **known** supplier/executive". "Known" is context | Replace with "claims to be a supplier/executive" (text) **and** shows an impersonation cue |
| T8 | `suspicious_domain_or_sender_identity` includes "odd spelling of the company domain". Recognising a look-alike needs the real domain, which is context (C `unusual_sender_domain`) | Restrict B to evidence **inside** the message: reply-to mismatch, free-mail for a company, display name vs address. Leave look-alikes to C |
| T9 | `unverified_payment_method_change`: "verified by calling a number from the same message is still present". The drafts' verification log is free text, so nobody can check where the number came from | Add a structured field `verification.callback_number_source` (on_file / from_message / unknown) to the context schema, and use `not_assessable` when unknown |
| **T11** | Some worked examples in NETRA_ML_TAXONOMY.md were adapted from the drafts. The `payment_reminder` example ("Invoice 536 … due tha") mirrors draft `nfmd-v2-0001`, which is **in calibration batch calib-01**, and the look-alike example uses the drafts' `-india.example` domain pattern. Examples that match items under review inflate agreement | Replace these examples with fresh ones not drawn from the pool before reviewers start. (Claude did not edit them: the examples are part of what is being approved.) |
| T10 | `payment_behaviour_deviation` cannot be assessed on any current record (no payment history) | Keep the label. Accept that calibration will show 100% `not_assessable` and that it cannot be learned until history exists |

## 4. Coverage limits of calibration (so approval is not over-read)

Calibration batch `calib-01` contains no examples of:
- **intents:** `payment_approval_request`, `urgent_payment_request`, `link_attachment_interaction`, `other_unknown`;
- **indicators:** `unusual_payment_channel`, `manipulated_invoice_details`, `insufficient_evidence`;
- **scenarios:** `fake_vendor_onboarding`, `unusual_channel_payment`;
- **channels:** sms, invoice_ocr, screenshot_ocr.

This is judged by proposed labels, and reviewers may still use any label. **These definitions will not be tested by
calibration.** They need a second calibration batch after human authors write examples
([../HUMAN_AUTHORING_WORKLIST.md](../HUMAN_AUTHORING_WORKLIST.md)).

## 5. Sign-off (to be completed by humans; leave blank until decided)

| Decision | Options | Decided by (pseudonymous ID) | Date | Choice |
|---|---|---|---|---|
| T1 not-applicable rule | as recommended / other | | | |
| T2 vendor_record_mismatch definition | as recommended / other | | | |
| T3 scenario for unconfirmed cases | pattern-if-malicious / new value / other | | | |
| T4 artificial_urgency meaning | explicit time pressure / unjustified only | | | |
| T5 invoice + same-day demand | urgent_payment_request / invoice_submission | | | |
| T6 contact changes | new intent / fold into bank change / keep general | | | |
| T7–T9 wording fixes | accept / amend | | | |
| **P-017 overall** | approve / approve with amendments / reject | | | |

Changes to the taxonomy after approval are versioned (v2.1). Records labelled under one version are not silently
relabelled under another.
