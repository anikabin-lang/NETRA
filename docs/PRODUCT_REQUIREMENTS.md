# Product Requirements — NETRA

Status of every requirement below: **Approved (not implemented)** unless stated. Implementation status
is tracked in [CONTEXT.md](../CONTEXT.md), not here.

Priority key: **P0** essential · **P1** important advanced · **P2** stretch/future.
Requirement IDs (`VI-xx`, `EV-xx`, …) are stable references for tests, issues and commits.

---

## 0. Platform and cross-cutting requirements

| ID | Requirement | Priority |
|---|---|---|
| PL-01 | User registration with email + password (Argon2id); email verification before workspace access | P0 |
| PL-02 | Server-side sessions with secure cookies; logout and session revocation | P0 |
| PL-03 | TOTP MFA enrolment, verification and recovery codes; owners/admins can require MFA for the business | P0 (MFA available), P1 (enforcement policy) |
| PL-04 | Business workspace creation; a user may belong to multiple businesses | P0 |
| PL-05 | Invitations by email with a role; acceptance creates a membership | P0 |
| PL-06 | RBAC with roles `owner`, `admin`, `finance_operator`, `approver_auditor` (permission matrix §8) | P0 |
| PL-07 | Tenant isolation via application authorisation + PostgreSQL RLS | P0 |
| PL-08 | Audit log of sensitive actions, viewable by `owner`, `admin`, `approver_auditor` | P0 |
| PL-09 | In-app notifications for pending approvals, completed analyses, incident updates | P0 (basic) |
| PL-10 | Personal API tokens (scoped, revocable, hashed) for CLI/extension | P1 |
| PL-11 | Rate limiting, request validation, CSRF, CORS restrictions | P0 |

## 1. Vendor Intelligence Engine

> **Status (Day 3, 2026-11-29): Implemented: VI-01 to VI-08, VI-10 and VI-11.** Vendor status is active, inactive or suspended
> (archive = inactive). Identifiers are split into contacts and domains. VI-08 is implemented more strictly: requester, verifier and
> approver must be three different people (D-046). VI-09 (configurable approval policies) and VI-12 (CSV import) are not implemented.
> Payment history (user-entered, correctable, duplicate-invoice detection) and business-context checks on Message check / evidence
> were added (D-047).

| ID | Requirement | Priority |
|---|---|---|
| VI-01 | Create, view, edit, archive vendor profiles (legal name, display name, GSTIN optional, address, notes) | P0 |
| VI-02 | Record vendor identifiers: email addresses, email domains, phone numbers, websites — each with verification status | P0 |
| VI-03 | Record payment methods: bank account (account number, IFSC, bank name, account holder name) and UPI ID | P0 |
| VI-04 | Payment methods have verification status: `pending_verification`, `verified`, `rejected`, `superseded`, `revoked` | P0 |
| VI-05 | **Never silently overwrite** trusted payment details. Any new/changed payment detail creates a **new version** and a **vendor change request** | P0 |
| VI-06 | Change requests record requester, source (manual / evidence / import), linked evidence, risk assessment, verifier(s), decision, reason, timestamps | P0 |
| VI-07 | Previous verified details are retained and visible in history after approval (status `superseded`) | P0 |
| VI-08 | The requester of a change cannot be its sole verifier | P0 |
| VI-09 | Configurable **two-person approval** for sensitive vendor changes | P1 |
| VI-10 | Record verification method (e.g. call-back to previously known phone number) and notes | P0 |
| VI-11 | Vendor history view: identity and payment-detail timeline | P0 |
| VI-12 | Bulk vendor import (CSV) — imported payment details start as `pending_verification` | P1 |

## 2. Multimodal Evidence Intake

| ID | Requirement | Priority |
|---|---|---|
| EV-01 | Submit evidence: pasted email content, `.eml` files, message text, PDF, images/screenshots, URLs | P0 |
| EV-02 | QR-code images | P1 |
| EV-03 | Audio recordings | P2 |
| EV-04 | Every evidence item stores: unique ID, business ID, uploader ID, original filename, declared + detected file type, size, SHA-256, storage reference, upload timestamp, source channel, processing status | P0 |
| EV-05 | Server-side type detection by content (magic bytes), allow-list of types, per-type size limits | P0 |
| EV-06 | Malware scan before processing; infected files quarantined and never parsed | P0 |
| EV-07 | Files stored in private object storage; never served inline as executable content; downloads via short-lived authorised URLs or proxied with `Content-Disposition: attachment` | P0 |
| EV-08 | Duplicate detection by SHA-256 within a business (link, don't re-store) | P0 |
| EV-09 | Processing status visible to the user (`received → scanning → queued → processing → processed` / `failed` / `quarantined`) | P0 |
| EV-10 | Evidence can be attached to a vendor change request, transaction, or incident | P0 |

## 3. AI Evidence Extraction

| ID | Requirement | Priority |
|---|---|---|
| EX-01 | Extract: sender name/email/domain, reply-to, recipients, phone numbers, URLs, invoice number/amount/date, vendor name, bank account, IFSC, UPI ID, payment instructions, requested amount, urgency/manipulation language | P0 |
| EX-02 | Deterministic parsers first (EML headers, PDF text layer, regex validators), then OCR / multimodal LLM where needed | P0 |
| EX-03 | Every extracted entity links to its evidence item and a locator (header name, page, character offsets or bounding box) | P0 |
| EX-04 | Record extractor, provider, model, model version, prompt version, schema version | P0 |
| EX-05 | Record extraction confidence separately from fraud risk | P0 |
| EX-06 | Validate model output against strict JSON schemas; reject/flag invalid output; never store unvalidated output as structured data | P0 |
| EX-07 | Extracted data is labelled `ai_inferred` / `extracted` and **never** treated as verified business data | P0 |
| EX-08 | QR decoding (UPI deep links `upi://pay?...`, URLs) | P1 |
| EX-09 | Speech-to-text for audio evidence | P2 |

## 4. Context-Aware Risk Engine

| ID | Requirement | Priority |
|---|---|---|
| RE-01 | Deterministic rules comparing evidence to vendor records (domain, beneficiary, invoice duplicates, amount discrepancies, unverified changes) — catalogue in [AI_ML_DESIGN.md](AI_ML_DESIGN.md) | P0 |
| RE-02 | AI contextual signals: impersonation, urgency, coercion, secrecy, payment-diversion intent, inconsistency | P0 |
| RE-03 | Output: classification (`low`/`medium`/`high`/`critical`), optional score, factors, evidence links, extraction confidence, rule/model per factor, recommended action | P0 |
| RE-04 | LLM output alone can never produce a `critical` classification nor lower a rule-derived classification | P0 |
| RE-05 | Business-configurable rule settings (enable/disable, thresholds, severities within bounds) | P1 |
| RE-06 | Assessments are immutable and versioned (engine version, rule-set version); re-assessment creates a new record | P0 |
| RE-07 | ML anomaly detection on structured history (amount outliers, behaviour deviation) | P2 |
| RE-08 | Language never asserts that an individual or account is criminal; uses "unverified", "does not match verified records", "previously linked to an incident in your workspace" | P0 |

## 5. Scam Intelligence Graph

| ID | Requirement | Priority |
|---|---|---|
| SG-01 | Persist entities (vendors, emails, domains, URLs, phones, UPI IDs, bank account fingerprints, invoices, transactions, evidence, incidents) per business | P0 (storage, used by rules) |
| SG-02 | Persist relationships (`appears_in`, `sent_by`, `associated_with`, `requests_payment_to`, `impersonates`, `connected_to`, `previously_reported_with`) with provenance and supporting evidence | P0 (storage) |
| SG-03 | Graph queries via Petgraph (neighbourhood, paths between entities, connected components) | P1 |
| SG-04 | Interactive graph visualisation in web app with "why connected" explanation | P1 |
| SG-05 | Strict per-business isolation; no cross-business edges | P0 |
| SG-06 | Privacy-preserving shared threat intelligence (consented, anonymised indicators) | P2 |

## 6. Payment Verification and Approval

| ID | Requirement | Priority |
|---|---|---|
| PA-01 | Record payment instructions/transactions under review (vendor, invoice, amount, beneficiary) | P0 |
| PA-02 | Run payment risk check comparing beneficiary to verified vendor methods | P0 |
| PA-03 | Approve/reject with approver identity, reason, timestamp; history retained | P0 |
| PA-04 | Configurable approval policies (e.g. two approvers above an amount, two approvers for vendor bank changes) | P1 |
| PA-05 | NETRA records decisions only — it never executes, blocks or approves payments on its own; user may record "paid externally" with reference | P0 |

## 7. Rapid Incident Response

| ID | Requirement | Priority |
|---|---|---|
| IR-01 | Create incident (manually or from a risk assessment) with classification, status, owner | P0 |
| IR-02 | Timeline of events (auto + manual), action history | P0 |
| IR-03 | Link evidence, entities, transactions, vendors | P0 |
| IR-04 | Financial impact (minor units), transaction references, bank contacted, complaint references | P0 |
| IR-05 | Guidance checklist (contact bank immediately, report via national cybercrime channels, preserve evidence) — informational, no guarantees | P0 |
| IR-06 | Evidence export (ZIP with manifest + SHA-256 hashes) | P1 |
| IR-07 | Downloadable incident report (PDF) | P1 |

## 8. Role permission matrix (initial)

| Capability | owner | admin | finance_operator | approver_auditor |
|---|:-:|:-:|:-:|:-:|
| Manage business settings, delete workspace | ✔ | — | — | — |
| Invite/remove users, change roles | ✔ | ✔ (not owner) | — | — |
| Create/edit vendors, request payment-detail change | ✔ | ✔ | ✔ | — |
| Verify/approve vendor change requests | ✔ | ✔ | — | ✔ |
| Upload evidence, run analysis | ✔ | ✔ | ✔ | ✔ |
| Record payment for review | ✔ | ✔ | ✔ | — |
| Approve/reject payment review | ✔ | ✔ | — | ✔ |
| Create/manage incidents | ✔ | ✔ | ✔ | ✔ (view + comment) |
| View audit logs | ✔ | ✔ | — | ✔ |
| Configure risk rules / approval policies | ✔ | ✔ | — | — |

Self-approval is never allowed regardless of role (VI-08). Open question OD-15: split approver and auditor.

## 9. Interfaces

| ID | Requirement | Priority |
|---|---|---|
| UI-01 | Web app (Next.js) covering all P0 workflows | P0 |
| UI-02 | Chrome MV3 extension: analyse selected text, check URL, submit to backend, show explanation, open investigation; minimum permissions (`storage`, `activeTab`, `scripting`, plus `contextMenus` when the context menu is added; host permission only for the NETRA API origin; P-009) | P1 |
| UI-03 | Rust CLI: bulk URL analysis, batch file analysis, fetch assessments, JSON reports | P2 |
| UI-04 | All clients use the same `/api/v1` contracts | P0 |

## 10. Non-functional requirements

| ID | Requirement |
|---|---|
| NF-01 | Security per [THREAT_MODEL_AND_SECURITY.md](THREAT_MODEL_AND_SECURITY.md) |
| NF-02 | Explainability: every risk factor shows source and evidence |
| NF-03 | Auditability: sensitive actions logged with actor and timestamp |
| NF-04 | Privacy: minimum data; encryption for bank account numbers; business data isolated |
| NF-05 | Usability: professional SaaS UI for non-technical finance users; plain-language explanations |
| NF-06 | Performance targets: **to be defined** after the first working pipeline (no numbers are claimed yet) |
| NF-07 | Accessibility: WCAG 2.1 AA target for the web app |
