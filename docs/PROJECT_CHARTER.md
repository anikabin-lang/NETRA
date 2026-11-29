# Project Charter — NETRA

**Multimodal AI-Powered Financial Scam Prevention & Rapid Response Platform**

| Field | Value |
|---|---|
| Domain | FinTech · Cybersecurity · Artificial Intelligence |
| Primary market | Indian MSMEs and small businesses |
| Status | Documentation foundation complete; implementation not started |
| Last reviewed | 2026-11-28 |

## 1. Mission

Protect Indian MSMEs and small businesses from financial scams — supplier impersonation, fraudulent
invoices, Business Email Compromise (BEC), suspicious payment instructions and payment diversion — by
understanding communications in their business context and helping people respond **before money is lost**.

> **Product promise:** Understand the communication. Verify it against business context. Identify the risk.
> Help the business respond before money is lost.

## 2. Problem statement

Small businesses pay suppliers based on emails, WhatsApp-style messages, PDF invoices and phone calls.
Fraudsters exploit this by impersonating known suppliers, sending look-alike emails, altering invoices,
or announcing "our bank account has changed". Accounts-payable staff typically lack:

- a trusted, versioned record of each supplier's verified contacts and payment details;
- a quick way to compare an incoming instruction against that record;
- a structured process requiring a second person to verify payment-detail changes;
- an organised way to collect evidence and act quickly once a fraud is suspected.

Generic URL scanners and chatbots evaluate a message in isolation. They do not know that
`accounts@vardhan-steels.example` is not the supplier's real domain, or that the IFSC on this invoice
differs from the one the business has paid for two years. **Business context is the missing signal.**

## 3. Objectives

1. Maintain a trusted, versioned **vendor intelligence** record per business.
2. Accept **multimodal evidence** (email/EML, text, PDF, images, screenshots, URLs, QR codes; audio later).
3. **Extract** structured facts from evidence with provenance and confidence.
4. Produce **explainable risk assessments** combining deterministic rules, AI contextual understanding and (optionally) ML.
5. Correlate entities in a per-business **scam intelligence graph**.
6. Enforce **human verification and approval** workflows for payment-detail changes and suspicious payments.
7. Support **rapid incident response** with timelines, evidence organisation and exportable reports.

## 4. Scope

### In scope
- Seven modules — see [PRODUCT_REQUIREMENTS.md](PRODUCT_REQUIREMENTS.md).
- Three interfaces: web application (primary), Chrome MV3 browser extension, Rust CLI.
- Multi-tenant SaaS architecture with strong tenant isolation.

### Out of scope (initially)
- Acting as a bank, payment gateway, PSP or regulated credit-decision system.
- Direct access to bank accounts, interception of UPI transactions, or blocking/reversing transfers.
- Automatic approval of any financial action.
- Guaranteed fraud detection, recovery of money, or verification of legal bank-account ownership.
- A global database of fraudulent entities. Cross-business shared intelligence is a P2 future feature requiring consent and anonymisation.
- Unrestricted access to users' mailboxes, messaging apps or banking apps.

## 5. Stakeholders and users

| Stakeholder | Interest |
|---|---|
| Accounts-payable executives | Fast, clear check before paying |
| Finance managers | Control over payment-detail changes, approvals, oversight |
| Procurement employees | Accurate vendor records |
| Business owners | Prevention of losses; peace of mind |
| IT / security administrators | User management, audit, security posture |
| Hackathon evaluators / future investors | Clear innovation, credible security, working demo |

Details: [USER_PERSONAS_AND_WORKFLOWS.md](USER_PERSONAS_AND_WORKFLOWS.md).

## 6. Key differentiators

1. **Context-aware** — compares evidence against the business's own verified vendor records, not just global blocklists.
2. **Hybrid, explainable risk** — every finding names the rule or model responsible and links to supporting evidence.
3. **Verification-first payment-change workflow** — versioned payment details, maker–checker approval, full history.
4. **Provenance-preserving evidence handling** — hashes, uploader, timestamps and links from every extracted fact to its source.
5. **Incident readiness** — structured timeline and exportable report to help when contacting a bank or reporting cybercrime.

## 7. Success criteria

### MVP (P0) success
- A finance operator can register vendors with verified payment details, upload a suspicious email/PDF/image/URL,
  and receive an explainable risk assessment within the demo scenario ([DEMO_PLAN.md](DEMO_PLAN.md)).
- A payment-detail change submitted via evidence or manually creates a **pending** change request and never
  replaces the verified details until an authorised human approves it.
- An incident can be created with a timeline, linked evidence and entities.
- Automated tests demonstrate that one business cannot read or modify another business's data (application layer and RLS).
- All sensitive actions appear in the audit log.

### Quality bars
- No secrets in the repository; no plaintext passwords; no floats for money.
- Every risk factor shows source (rule/model), evidence and explanation.
- Documentation reflects the actual implementation state.

## 8. Constraints and principles
- Security-first; least privilege; untrusted-input handling for all evidence.
- Simple, maintainable architecture — modular monolith ([ADR-0001](decisions/ADR-0001-modular-monolith.md)).
- Synthetic data only.
- Honest product claims (see §4 Out of scope).

## 9. Priorities
P0 essential · P1 important advanced · P2 stretch/future — see [DEVELOPMENT_ROADMAP.md](DEVELOPMENT_ROADMAP.md).
The P0 experience must be complete before optional features are allowed to compromise it.
