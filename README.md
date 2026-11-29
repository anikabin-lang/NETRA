<div align="center">

# NETRA

### Multimodal AI-Powered Financial Scam Prevention & Rapid Response Platform

**Understand the communication. Verify it against business context. Identify the risk. Help the business respond before money is lost.**

`FinTech` · `Cybersecurity` · `Artificial Intelligence` · Built for Indian MSMEs

**Hackathon:** Open Innovation: Build Real-World AI Solutions · Impact area **FinTech & Financial Inclusion** (financial fraud detection)

**Project status: 🟡 Working prototype. Identity and tenancy, NETRA's own trained model (advisory), local OCR document pipeline, and Vendor Intelligence with business-context checks are implemented and tested. Evidence storage, payment review and incident response are next**

</div>

---

## Overview

NETRA helps small and medium businesses stop **supplier impersonation, fraudulent invoices, Business Email
Compromise (BEC), suspicious payment instructions and payment diversion**, before a payment is made.

It is not a generic URL checker or a scam-detection chatbot. NETRA checks every suspicious email, invoice,
screenshot, link or QR code against the business's own **verified supplier records**. It explains each
mismatch with supporting evidence and routes sensitive changes through **human verification**. If money has
already been lost, it helps the team organise a fast, well-documented incident response.

## The problem

Indian MSMEs pay suppliers based on emails, chat messages and PDF invoices. Fraudsters exploit this:

- 📧 An email from `accounts@vardhan-steels.example` looks just like the real supplier at `vardhansteel.example`.
- 🏦 "Our bank account has changed due to an audit. Please pay today."
- 🧾 A genuine-looking invoice whose bank details have been quietly altered.
- 📱 A QR code that pays a different UPI ID.

Generic tools judge each message in isolation. They can't know that this IFSC differs from the one the
business has paid for two years, or that the sender's domain is one character off. **The missing signal is
business context.** NETRA provides it.

## What the working prototype does today

1. **Vendor Intelligence**: register suppliers, verify their email domains and contacts, and store bank/UPI details
   **encrypted (AES-256-GCM) and versioned**. A new or changed payment method needs **three different people**
   (requester, verifier who calls a previously verified contact, approver). The old method stays active until approval.
2. **Message check**: paste a supplier message. NETRA-BEC, a classifier we fine-tuned ourselves (XLM-R base, ONNX,
   runs locally), returns advisory intent and manipulation signals. Deterministic business-context rules compare the
   sender, bank details, GSTIN and invoice against the verified vendor record.
3. **Upload evidence**: a PDF invoice, scanned page, screenshot or `.eml` is processed locally (native PDF text,
   PaddleOCR for scans, QR detection without opening links). Extracted bank details are masked and always need
   human confirmation. The same business-context rules then run.
4. The result is **requires verification**, **no discrepancy found** or **insufficient context**, with each finding
   naming its source. The model never decides the outcome, approves anything or changes vendor records.

Why not a generic phishing filter? A well-written "our bank account has changed" email from a lookalike domain
contains no malicious link or attachment. It is only suspicious **compared with what the business already knows**
about that supplier. That comparison is what NETRA adds.

**AI honesty note:** NETRA's runtime AI is *discriminative* (a fine-tuned text classifier and OCR), not generative.
The prototype itself was built as a prompt-driven, AI-assisted ("vibe-coded") project with Claude Code, and
generative AI drafted the synthetic training examples (labelled as machine-proposed, never as human-reviewed).

## Who it's for

| User | What NETRA gives them |
|---|---|
| Accounts-payable executives | A fast, explained "is this safe to pay?" check |
| Finance managers / approvers | A review queue with evidence, vendor history and recorded decisions |
| Procurement teams | One trusted, versioned record per supplier |
| Business owners | Visibility of risks and assurance that bank-detail changes are verified |
| IT / security administrators | Users, roles, MFA, audit logs and incident handling |

## Main use cases

1. Check a suspicious "bank details changed" email against the supplier's verified payment details.
2. Analyse PDF invoices, screenshots, URLs and QR codes for mismatches and manipulation.
3. Require verification and approval before any supplier payment detail becomes trusted.
4. Review payment instructions before releasing money outside NETRA.
5. Run an incident: timeline, evidence, entities and an exportable report for the bank or authorities.

## Product modules

| # | Module | Purpose | Priority | Status |
|---|---|---|---|---|
| 1 | **Vendor Intelligence Engine** | Verified supplier identities and **versioned, encrypted** payment details. Changes need three people and are never silently overwritten | P0 | Implemented (Day 3) |
| 2 | **Multimodal Evidence Intake** | Email/EML, text, PDF, images, URLs (P0); QR (P1); audio (P2), with hashes and provenance | P0 | Partial: per-request upload of PDF/image/EML/text; persistent evidence storage planned |
| 3 | **AI Evidence Extraction** | Parsers, local OCR (PaddleOCR) and NETRA-BEC extract senders, invoices, bank/UPI details and manipulation cues into strict schemas | P0 | Implemented (advisory; LLM provider undecided, OD-01) |
| 4 | **Context-Aware Risk Engine** | Deterministic rules, AI contextual signals and optional ML, combined into **explainable** risk | P0 | Partial: deterministic business-context rules; model signals shown separately, not scored |
| 5 | **Scam Intelligence Graph** | Per-business entity graph (domains, accounts, UPI IDs, invoices, incidents) showing *why* entities are connected | P0 storage / P1 UI | Planned |
| 6 | **Payment Verification and Approval** | Maker–checker review, optional two-person approval, full decision history | P0 / P1 | Partial: three-person approval of payment-method changes; payment review planned |
| 7 | **Rapid Incident Response** | Incident timelines, linked evidence/entities, response checklist, exports | P0 / P1 | Planned |

## How it works

```mermaid
flowchart LR
    A["Suspicious email, invoice,<br/>screenshot, URL or QR"] --> B["Evidence intake<br/>hash · scan · store"]
    B --> C["Extraction<br/>parsers · OCR · NETRA-BEC"]
    C --> D{"Risk engine"}
    V[("Verified vendor<br/>records")] --> D
    G[("Business history<br/>& intelligence graph")] --> D
    D --> E["Explainable result<br/>factors · evidence · action"]
    E --> F["Human review<br/>approve / reject"]
    E --> I["Incident response"]
```

## Architecture

A **Rust modular monolith** ([ADR-0001](docs/decisions/ADR-0001-modular-monolith.md)) serves three clients through
one versioned API. PostgreSQL with Row-Level Security enforces tenant isolation, and original evidence is kept in
private object storage.

```mermaid
flowchart TB
    subgraph Clients
        W["Web app<br/>Next.js · React · TypeScript"]
        X["Browser extension<br/>Chrome MV3 · TypeScript"]
        C["CLI<br/>Rust · Clap"]
    end
    subgraph Backend["NETRA backend (Rust · Axum · Tokio)"]
        API["HTTP API /api/v1"]
        WK["Evidence worker"]
    end
    W & X & C --> API
    API --> PG[("PostgreSQL + RLS")]
    WK --> PG
    API & WK --> OS[("Private object storage")]
    WK --> SB["Sandboxed parsers"]
    WK --> AI["Model / OCR workers<br/>(NETRA-BEC ONNX, PaddleOCR)"]
```

Full details: [docs/SYSTEM_ARCHITECTURE.md](docs/SYSTEM_ARCHITECTURE.md).

## Technology stack

| Layer | Technology |
|---|---|
| Backend | Rust, Axum, Tokio, SQLx, Serde, Reqwest, Tower/tower-http, Tracing, Petgraph |
| Database | PostgreSQL, SQLx migrations, Row-Level Security, JSONB |
| Web | Next.js, React, TypeScript, shadcn/ui, Tailwind CSS |
| Browser extension | Chrome Manifest V3, TypeScript |
| CLI | Rust, Clap |
| AI / ML | NETRA-BEC (fine-tuned XLM-R base, ONNX Runtime in an isolated Node worker), PaddleOCR 3.7 + OpenCV QR in an isolated Python worker, PyTorch/Transformers offline training; LLM provider optional and undecided (OD-01) |
| Infrastructure | Docker, Docker Compose, environment-based configuration |

## Key differentiators

- **Context over guesswork.** Findings come from comparing evidence with *your* verified vendor data, not just global blocklists.
- **Explainable by design.** Every risk factor names the rule or model behind it and links to the evidence.
- **AI that can't move money.** AI cannot approve, verify or change payment details. Extraction confidence is kept separate from fraud risk.
- **Verification-first workflow.** Payment details are versioned, maker–checker is enforced, and history is preserved.
- **Security as a feature.** Argon2id, server-side sessions with CSRF protection, PostgreSQL RLS tenant isolation with a non-privileged runtime role, and append-only audit logs (implemented); AES-256-GCM encrypted bank/UPI data with keyed HMAC fingerprints (implemented); TOTP MFA, sandboxed parsing and SSRF protection for URL analysis (planned).
- **Incident-ready.** Evidence with hashes, timelines and reports to support fast escalation to banks and cybercrime authorities.

## Interfaces

| Interface | Purpose | Priority | Status |
|---|---|---|---|
| Web application | Primary experience: workspace, vendors, evidence, risk, approvals, incidents, audit | P0 | Sign-in, workspaces, invitations, Message check (model + business context), Vendor Intelligence and change approvals implemented; other modules planned |
| Browser extension | Check selected text or URLs, submit evidence, open the investigation | P1 | Skeleton (popup, service worker, on-demand content script) |
| CLI | Bulk URL and file analysis, JSON reports | P2 | Skeleton (`netra health`) |

## What NETRA does not do

NETRA supports human decisions. It does **not** access bank accounts or intercept UPI transactions. It cannot
block or reverse transfers, approve payments automatically, guarantee detection or recovery, or verify the legal
ownership of a bank account. Development and demos use **synthetic data only**.

## Project status and roadmap

| Phase | Scope | Status |
|---|---|---|
| 0 | Documentation and project foundation | ✅ Implemented |
| 1 | Repository scaffolding and dev environment | ✅ Implemented |
| 2 | Identity, tenancy, RBAC, audit | ✅ Implemented (MFA and email verification deferred) |
| 3 | Vendor intelligence and change approvals | Implemented (Day 3) |
| 4 | Evidence intake | Partial (per-request; storage planned) |
| 5 | AI evidence extraction | Implemented (advisory model + local OCR) |
| 6 | Risk engine and payment review | Planned |
| 7 | Incident response | Planned |
| 8 | P0 integration and demo hardening | Planned |
| 9 | P1: graph UI, QR, extension, two-person approval, reports | Planned |
| 10 | P2: audio, ML anomaly detection, CLI, shared intelligence | Deferred |

See [docs/DEVELOPMENT_ROADMAP.md](docs/DEVELOPMENT_ROADMAP.md).

## Documentation

| | |
|---|---|
| 📌 [CONTEXT.md](CONTEXT.md) | Current project state |
| 📚 [docs/README.md](docs/README.md) | Full documentation index |
| 🎯 [Project charter](docs/PROJECT_CHARTER.md) · [Requirements](docs/PRODUCT_REQUIREMENTS.md) · [Personas & workflows](docs/USER_PERSONAS_AND_WORKFLOWS.md) | Product |
| 🏗️ [Architecture](docs/SYSTEM_ARCHITECTURE.md) · [Database](docs/DATABASE_SCHEMA.md) · [API](docs/API_SPECIFICATION.md) · [AI/ML](docs/AI_ML_DESIGN.md) | Design |
| 🔐 [Threat model](docs/THREAT_MODEL_AND_SECURITY.md) · [SECURITY.md](SECURITY.md) | Security |
| 🧪 [Testing](docs/TESTING_AND_QUALITY.md) · [Setup](docs/DEVELOPMENT_SETUP.md) · [Decisions](docs/DECISIONS.md) | Engineering |

## Getting started

Prerequisites: Rust 1.100.1 via rustup (pinned by `rust-toolchain.toml`), Node.js, and Docker Desktop.

```sh
cp .env.example .env                # replace every replace-with-* placeholder (three distinct passwords)
docker compose up -d --wait         # PostgreSQL 18.7 on 127.0.0.1:5433
scripts/db/provision.sh             # creates the netra_migrator and restricted netra_app roles
cargo run -p netra-server           # API on http://127.0.0.1:8080
curl http://127.0.0.1:8080/health/ready

cargo run -p netra-cli -- health    # CLI
(cd web && npm install && npm run dev)            # web app on http://localhost:3000
(cd extension && npm install && npm run build)    # then load extension/dist unpacked in Chrome
```

Full details, checks and troubleshooting: [docs/DEVELOPMENT_SETUP.md](docs/DEVELOPMENT_SETUP.md).

## Demo

A scripted browser demo (`web/e2e/vendor-demo-e2e.mjs`, 40 checks, test fixtures only) walks through a supplier
bank-change attack end to end. The presenter flow is in [docs/SUBMISSION_READINESS.md](docs/SUBMISSION_READINESS.md#n-final-demo-story)
and [docs/DEMO_PLAN.md](docs/DEMO_PLAN.md). Compliance evidence: [docs/HACKATHON_COMPLIANCE.md](docs/HACKATHON_COMPLIANCE.md).
Deployment target: Google Cloud Run ([deploy/cloudrun/README.md](deploy/cloudrun/README.md)); not yet deployed.

## Screenshots

Not yet included in the repository (kept out to respect the 10 MB limit). The demo scripts save screenshots locally.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Coding agents must follow [AGENTS.md](AGENTS.md).

## Security

Please do not report vulnerabilities in public issues. See [SECURITY.md](SECURITY.md).

## License

No license has been selected yet (open decision OD-12). Until one is chosen, all rights are reserved by the project owner.
