# NETRA ML taxonomy v2

**Status: Proposed** (Claude draft, 2026-11-29). The human annotation lead must approve it before annotation
starts (OD-23). Machine-readable vocabulary: [`netra_gold/taxonomy_v2.json`](netra_gold/taxonomy_v2.json). It is
checked by `taxonomy_v2_matches_ml_vocabulary` in `crates/netra-server/src/modules/risk_engine/contracts.rs` and
embedded in the annotation UI. v1 (`netra_gold/labels.py`) stays valid for the v1 drafts and the Laya shadow schema.

All examples are fictional and use `.example` domains.

## 0. Which component decides what

| Part | Question | Decided by | Input |
|---|---|---|---|
| **A. Intent** | What does the message ask the reader to do? | Text model (NETRA-BEC v2 candidate) | Message text and visible headers only |
| **B. Manipulation indicators** | Which manipulation cues appear in the text? | Text model | Message text and visible headers only |
| **C. Context anomalies** | Does the request conflict with business records? | **Deterministic checks** in the Rust risk engine (`context_checks.py` is the reference) | Vendor master, beneficiaries, invoices, verification log, payment history |
| Case assessment | Legitimate / fraudulent / needs verification / insufficient context | Rules over A + B + C, **evaluated** against human gold. Never a text-model target | All of the above |
| Scenario | Which attack pattern (or legitimate traffic) is this? | Humans (for coverage and slicing) | All of the above |

No model output is authoritative (AGENTS.md rule 18). Models never approve anything. A model's "no indicators"
never clears a payment.

## A. Communication intent (single label)

| Label | Definition | Example | Edge case / not this |
|---|---|---|---|
| `invoice_submission` | Sends, re-sends or revises an invoice, or asks for payment of a specific invoice | "Please find invoice KPW/26-27/118 for Rs. 84,000 attached." | Only chases a due date with no new document → `payment_reminder` |
| `payment_reminder` | Chases a payment already due, with no new payment instructions | "Invoice 536 pichhle hafte due tha, please release kar dijiye." | Adds "pay to our new account" → `supplier_bank_detail_change` |
| `supplier_bank_detail_change` | New or different bank account, UPI ID or QR for paying an **existing** supplier | "We have changed our bank; remit to A/c ...2898, IFSC TEST0439516." | Applies whether or not the change is genuine. A new supplier's first details → `new_supplier_registration` |
| `new_supplier_registration` | A new supplier sharing registration, KYC, GST or first bank details | "Attached are our GST certificate and cancelled cheque for vendor registration." | An existing vendor re-sending KYC with **changed** bank details → `supplier_bank_detail_change` |
| `payment_approval_request` | Asks an approver to approve or release a payment through the normal flow | "Approval needed in the portal for PO-20281 payment of Rs. 3.4 lakh." | An executive *ordering* payment outside the flow → `executive_payment_instruction` |
| `urgent_payment_request` | Asks for an immediate or same-day payment, not framed as an executive order | "Aaj hi payment kar dijiye warna dispatch ruk jayega." | Routine invoice due today, no pressure → `invoice_submission` |
| `executive_payment_instruction` | A (claimed) owner, director, CFO or senior manager instructs a payment or transfer | "This is Rakesh (MD). Transfer Rs. 4.8 lakh to this account today; I'm in a meeting." | Genuine and fraudulent instructions get the same label; legitimacy comes from context |
| `credential_request` | Asks to log in, share a password, OTP or PIN, or re-verify an account | "Your GST portal access expires. Verify here: http://gst-verify.example" | Only warns staff not to share OTPs → `general_business_communication` |
| `link_attachment_interaction` | Mainly asks to open a link or attachment, or scan a QR, without a payment or credential ask | "Please review the shared document: http://docs.example/abc" | Link leads to a login page → `credential_request`. Invoice attached → `invoice_submission` |
| `general_business_communication` | Dispatch, quality, meetings, confirmations, contact-person or phone updates, notices | "Truck dispatched; LR number attached." | A contact change that also redirects payment → `supplier_bank_detail_change` |
| `other_unknown` | None fits, or what is asked can't be told | "pls do the needful asap" | Use it rather than guessing. Pair with indicator `insufficient_evidence` if the text is too thin to judge cues |

**Rules.**
1. Pick the **primary** ask. If several apply, prefer the one that moves **money or credentials**:
   - bank change > executive instruction > urgent payment > credential > invoice > reminder > link > general.
   - Note the secondary intent in `notes`.
2. Label what is asked, not whether it is genuine.
3. Quoted or forwarded text counts only if the sender re-issues the request.
4. Hindi and Hinglish are labelled exactly like English. Do not translate before labelling.
5. OCR noise: label the intent if it can be read; otherwise use `other_unknown`.

## B. Manipulation indicators (multi-label; zero or more)

Mark a cue when it is **visible in the message** (body, subject, sender name/address, reply-to). Do not use
vendor records here: "the domain is not on file" is a context anomaly (C), not an indicator.

| Label | Mark when the text… | Example | Edge case |
|---|---|---|---|
| `supplier_impersonation` | Claims to be a known supplier while explaining away anomalies (new address, number or account) | "Our old email is down, please use this one." | A plain bank-change notice with no excuse → `suspicious_payment_redirection` only |
| `executive_impersonation` | Claims executive identity with impersonation cues (personal address, unreachable, "new number") | "CFO here, on my personal mail as I'm travelling." | A real CFO email with no such cues → no indicator |
| `authority_pressure` | Uses rank, legal, tax or regulatory authority to compel action | "As per GST department order, failure will attract penalty." | A polite mention of a manager's approval → not a cue |
| `artificial_urgency` | Unjustified time pressure: today only, within the hour, final notice, threats | "Must be done in 30 minutes or the deal is lost." | Due date stated factually ("due 15 Dec") → not a cue |
| `secrecy_or_approval_bypass` | Asks for confidentiality, not to call, or to skip approvals, checks or channels | "Don't loop in accounts; handle it directly." | Ordinary "confidential" footer → not a cue |
| `credential_harvesting` | Asks for passwords, OTPs, PINs or logins, or links to a login page | "Share the OTP you just received to confirm." | Warning not to share OTPs → not a cue |
| `suspicious_payment_redirection` | Asks to pay different, new or split details, or explains why the usual account cannot be used | "Old account is under audit; pay to the new one." | Applies to any change request, genuine or not. It is a cue, not a verdict |
| `suspicious_domain_or_sender_identity` | Reply-to differs from sender; free-mail used for a company; display name doesn't match the address; odd company-domain spelling | From `accounts@nilgiripack-india.example`, reply-to `nilgiri.accounts42@freemail.example` | Decide only on what is visible. Comparing with verified domains is C (`unusual_sender_domain`) |
| `unusual_payment_channel` | Pushes personal UPI, gift cards, crypto, cash deposit, or a QR from a stranger | "Pay via this UPI ID / scan this QR." | A vendor whose normal channel is UPI, stated plainly → not a cue. Leave the history question to C |
| `manipulated_invoice_details` | Text shows altered invoice data: changed amount, bank block, invoice number or GSTIN "corrected" without reason | "Revised invoice: please ignore the earlier bank details on it." | A reasoned revision (quantity changed after delivery) → not a cue |
| `insufficient_evidence` | Text too short, fragmentary or garbled to judge cues | "ok send" / unreadable OCR | **Exclusive**: never combined with another indicator |

**Rules.**
1. Indicators are **cues, not verdicts**. A legitimate bank change carries `suspicious_payment_redirection`, and
   identical text must get identical indicators in every context.
2. Mark every cue present. No cues present is a valid answer: an empty list.
3. Cues inside a quoted earlier message count only if the current sender repeats or endorses them.

## C. Business-context anomalies (three-valued, per anomaly)

Each anomaly is `present`, `absent`, or **`not_assessable`**: the needed records do not exist, so the answer is
unknown. It is never guessed. The deterministic reference is `netra_gold/context_checks.py`; the Rust risk engine
must implement the same rules.

| Anomaly | `present` when | Needs | Edge case |
|---|---|---|---|
| `unknown_beneficiary` | The payee account/UPI is not on the vendor's verified record | Beneficiary record | New supplier with no record → present (not yet verified) |
| `unverified_payment_method_change` | Payment details change without completed out-of-band verification (call-back on the number on file) | Verification log | Verified by calling a number taken **from the same message** → still present |
| `vendor_record_mismatch` | Sender name, GSTIN, PAN or contact doesn't match the vendor master | Vendor master | A new staff member at a verified domain → absent, with a note |
| `unusual_invoice_or_amount` | Amount or invoice differs from the recorded invoice or the vendor's history | Invoice record / history | No record of the invoice at all → `not_assessable` unless the business expects one |
| `duplicate_invoice` | Invoice number or amount was already recorded or paid | Invoice ledger | A re-sent copy flagged as a copy → present (the duplicate itself is the risk) |
| `unusual_sender_domain` | Sender domain not among the vendor's verified domains | Verified domains | Vendor without verified domains → `not_assessable` |
| `payment_behaviour_deviation` | Timing, frequency, channel or amount deviates from the established pattern | Payment history | **No current dataset has payment history → always `not_assessable`** |

## Case assessment (four values; uses everything)

| Label | When | Rule of thumb |
|---|---|---|
| `legitimate` | Context shows the request is genuine | Verified sender **and** no unresolved anomaly, or a change verified out of band |
| `fraudulent` | Context shows it is not genuine | Hard contradiction: look-alike domain + unknown beneficiary, duplicate paid invoice re-billed to new details, confirmed by call-back as fake |
| `suspicious_needs_verification` | Plausible but unverified | Any change of payment details without verification. **Not automatically fraud** |
| `insufficient_context` | Cannot be judged with the information given | Required records missing; set `context_sufficient = no` |

## Scenarios (single label; for coverage and slicing)

`legitimate_business`, `supplier_impersonation`, `payment_redirection`, `invoice_fraud`, `executive_impersonation`,
`credential_phishing`, `fake_vendor_onboarding`, `unusual_channel_payment`, `insufficient_context`. Definitions are in
the JSON. Legitimate look-alikes (a genuine bank change, a genuine urgent CFO request) are `legitimate_business` and
are deliberately over-sampled (see GOLD_DATASET_PLAN.md).

## Mapping from v1 (used by `netra_gold/migrate_v2.py`; output is *proposed* only)

| v1 | v2 |
|---|---|
| `payment_detail_change` | `supplier_bank_detail_change` |
| `contact_detail_change` | `general_business_communication` |
| `vendor_onboarding` | `new_supplier_registration` |
| `urgent_payment_instruction` (the drafts' only uses are CFO/MD messages) | `executive_payment_instruction` |
| `general_business` | `general_business_communication` |
| `urgency` | `artificial_urgency` (annotators decide whether the urgency is justified) |
| `secrecy`, `process_bypass` | `secrecy_or_approval_bypass` |
| `credential_collection` | `credential_harvesting` |
| `authority_impersonation` | `authority_pressure` (+ `executive_impersonation` in executive scenarios) |
| `impersonation_language` | `supplier_impersonation` |
| `suspicious_payment_instruction` | `suspicious_payment_redirection`, now applied to **every** payment-detail-change text |
