# Data Dictionary

Definitions of NETRA's business, financial, evidence and intelligence concepts. Table-level detail
lives in [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md); this document defines **meaning**.

## 1. Trust and provenance vocabulary (used everywhere)

NETRA must always distinguish *where* a fact came from. These labels are shown in the UI and stored with data.

| Term | Meaning | Can it be relied on for payment? |
|---|---|---|
| **Verified record** | Data an authorised user of the business explicitly verified through a recorded process (e.g. call-back to a known phone number), with verifier and timestamp | Yes, as the business's reference — still not proof of legal account ownership |
| **Pending verification** | Data entered or proposed but not yet verified | No |
| **User report** | A statement made by a NETRA user (e.g. "this email was a scam") | No — an allegation, not a finding |
| **External indicator** | Data from an external reputation source (P2) | No — context only |
| **Extracted** | Value obtained from evidence by a deterministic parser (EML header, PDF text) | No — it says what the evidence *claims* |
| **AI-inferred** | Value or judgement produced by an LLM/ML model | No — must be labelled as inference |
| **Rule-inferred** | Conclusion produced by a deterministic rule (e.g. "domain does not match") | Explanation only; decisions remain human |

## 2. Business and identity entities

| Term | Definition |
|---|---|
| **Business** (tenant) | An organisation workspace (`business_name`, `business_type`, `business_metadata`). All business data is owned by exactly one business. |
| **Business type** | `sole_proprietorship`, `partnership`, `llp`, `private_limited`, `public_limited` or `other`. |
| **User** | A person with a NETRA login (`name`, normalised `email`, Argon2id `password_hash`, `account_status`). May belong to several businesses. |
| **Account status** | `active` (can sign in), `locked` or `disabled` (cannot sign in; existing sessions stop working at once). |
| **Membership** | A user's role within one business; `status` is `active`, `suspended` or `removed`. Only active memberships grant access. |
| **Invitation** | A pending offer of a role (never `owner`) in one business, bound to one email address, single-use, valid for 7 days. Only the SHA-256 of its token is stored. |
| **Session** | A server-side login (`auth_sessions`) referenced by an opaque random token in an HttpOnly cookie. Only the token's SHA-256 is stored. It ends at its absolute expiry, after an idle period, or when revoked. |
| **CSRF token** | A per-session value derived from the session token. The web app sends it in `X-CSRF-Token` on state-changing requests. Never stored. |
| **Tenant context** | The transaction-local PostgreSQL settings `app.current_business_id` / `app.current_user_id`. The backend sets them only after verifying membership; RLS then restricts queries to them. |
| **Audit event** | An append-only record of a sensitive action (`action`, actor, business, resource, non-sensitive `metadata`). Platform events (sign-ins) have no business. |
| **Role** | `owner` (full control incl. workspace), `admin` (users, settings, approvals), `finance_operator` (day-to-day vendor, evidence, payment entry), `approver_auditor` (verify/approve changes and payments, read audit). |
| **API token** | Scoped, expiring, revocable credential for the CLI/extension, valid for one user and one business (planned, P-016). |

## 3. Vendor intelligence

| Term | Definition |
|---|---|
| **Vendor** | A supplier the business pays. |
| **Vendor identifier** | An email address, email domain, phone number or website associated with a vendor, with verification status. |
| **Verified domain** | An email domain the business has verified belongs to the vendor; senders from other domains claiming to be the vendor are flagged. |
| **Payment method** | A bank account (account number + IFSC + bank + holder name) or UPI ID belonging to a vendor. |
| **Payment method version** | An immutable snapshot of payment details. Changes create a new version; old versions are kept. |
| **Vendor change request** | A request to add/replace/revoke a payment method or change identifiers. Requires human verification before taking effect. |
| **Vendor verification** | A recorded approve/reject decision on a change request by an authorised user, with method and notes. |
| **Two-person approval** | Policy requiring two distinct authorised approvers (neither being the requester). |
| **Vendor contact** (Day 3) | One email address or phone number of a person at the vendor, with a verification status. Verified contacts are the trusted channels for confirming payment changes. A display name is never identity proof. |
| **Effective status** | A `verified` contact/domain whose `review_due_at` has passed is treated (and shown) as `expired`. |
| **Trusted channel** | A vendor contact that was verified **before** a change request was created. Only such a contact can verify that request. |
| **Read-back confirmation** | During verification, the vendor reads the full new account number/UPI ID over the trusted channel. NETRA compares it with the encrypted proposal (match required; value not stored). |
| **Requester / verifier / approver** | The three distinct people a payment change needs (D-046). |
| **Payment record** | A payment the business says it made to a vendor (user-entered, `unverified` until a second person checks it; never bank-confirmed). Corrections create a new record. |
| **Format validated** | An identifier (GSTIN, IFSC, UPI ID) passes format/checksum rules. Not verification. |
| **Internally verified** | An authorised member attested they checked it. Not an official or bank verification. |
| **Lookalike domain** | A sender domain that resembles a vendor's verified domain (contains its name or is within 2 edits) but is not it. Flagged, never trusted. |
| **Business-context outcome** | `requires_verification` / `no_discrepancy_found` / `insufficient_context` (D-047). Not a probability. |

## 4. Financial

| Term | Definition |
|---|---|
| **Amount (minor units)** | Integer count of the currency's minor unit. INR: 1 rupee = 100 paise; ₹1,25,000.50 = `12500050`. Never floating point. |
| **Currency** | ISO 4217 code, default `INR`. |
| **Invoice** | A bill from a vendor, recorded manually or from evidence. |
| **Transaction / payment instruction** | A payment the business intends to make, recorded for review. NETRA does not execute it. |
| **Beneficiary** | The bank account or UPI ID money would be sent to. |
| **Payment approval** | A human approve/reject decision on a transaction, with reason. |
| **Paid externally** | User-recorded status meaning the payment was executed outside NETRA (e.g. in net banking). |
| **IFSC** | Indian Financial System Code identifying a bank branch; format `^[A-Z]{4}0[A-Z0-9]{6}$`. Format validity ≠ existence. |
| **UPI ID / VPA** | Unified Payments Interface address `handle@psp`. Normalised lowercase. |
| **GSTIN** | 15-character GST identification number (optional vendor attribute). |
| **Account fingerprint** | Keyed HMAC-SHA-256 of a normalised account number (per-business key). Allows matching without exposing the number. Not reversible without the key. |

## 5. Evidence and extraction

| Term | Definition |
|---|---|
| **Evidence** | Any submitted item: email text, `.eml`, message text, PDF, image/screenshot, URL, QR image, audio. Always untrusted. |
| **Evidence hash** | SHA-256 of the exact uploaded bytes; proves the file has not changed. |
| **Extraction** | One run of one extractor (parser, OCR, LLM, QR, STT) over one evidence item, with tool/model/version metadata. |
| **Extracted entity** | A single value found in evidence (e.g. an IFSC), with a locator and confidence. |
| **Locator** | Where in the evidence the value was found (header, page + bounding box, character offsets). |
| **Extraction confidence** | How confident the extractor is that it read the value correctly (0–1). **Not** a fraud probability. |

Extracted entity types: `person_name`, `email_address`, `email_domain`, `reply_to`, `phone`, `url`, `domain`,
`invoice_number`, `invoice_date`, `amount`, `vendor_name`, `bank_account`, `ifsc`, `bank_name`,
`account_holder_name`, `upi_id`, `payment_instruction`, `urgency_cue`, `gstin`.

## 6. Risk

| Term | Definition |
|---|---|
| **Risk assessment** | An immutable evaluation of one subject (evidence, transaction, change request, invoice). |
| **Risk factor** | One finding contributing to an assessment, attributed to a rule, AI signal or ML model, with evidence references. |
| **Risk classification** | `low` (no significant concern found), `medium` (unusual — verify), `high` (strong mismatch with verified records or multiple red flags — do not pay until verified), `critical` (payment would go to an unverified beneficiary under impersonation/diversion indicators — stop and escalate). |
| **Risk score** | Optional 0–100 composite of factor weights for ranking. **Not a probability of fraud.** |
| **Recommended action** | Concrete next step for the user, e.g. call the vendor on the verified phone number. |

## 7. Scam Intelligence Graph

| Term | Definition |
|---|---|
| **Threat entity** | A node: vendor, email address, domain, URL, phone, UPI ID, bank account fingerprint, invoice, transaction, evidence, incident. Named "threat entity" for the graph, but most nodes are benign. |
| **Relationship** | A directed edge with type, provenance and supporting evidence. |
| `appears_in` | Entity occurs in an evidence item. |
| `sent_by` | Evidence/message was sent by an email address/phone. |
| `associated_with` | Generic verified or reported association (e.g. domain ↔ vendor). |
| `requests_payment_to` | Evidence/invoice asks for payment to a beneficiary. |
| `impersonates` | An entity appears to imitate a vendor (rule- or AI-inferred; always labelled as inference). |
| `connected_to` | Derived connection (e.g. shared beneficiary across evidence). |
| `previously_reported_with` | Entity was linked to an earlier incident **in the same business**. |

## 8. Incident response

| Term | Definition |
|---|---|
| **Incident** | A suspected or confirmed scam event the business is handling. |
| **Incident classification** | `bec`, `vendor_impersonation`, `invoice_fraud`, `payment_diversion`, `phishing_link`, `other`. |
| **Incident status** | `open` → `investigating` → `contained` → `reported` → `closed`. |
| **Timeline event** | An append-only record of something that happened or was done during the incident. |
| **Financial impact** | Amount (minor units) believed lost or at risk, as known. |
| **Evidence export** | Bundle of evidence files with a manifest of SHA-256 hashes (P1). |
