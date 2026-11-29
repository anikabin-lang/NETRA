# Development Roadmap

> Phase status: **Proposed · Approved · In Progress · Implemented · Verified · Deferred**.
> The live status of the current phase is in [CONTEXT.md](../CONTEXT.md). Priorities follow P0/P1/P2;
> the P0 experience must be complete before P1/P2 work is allowed to compromise it.

## Phase overview

```mermaid
flowchart LR
    P0["Phase 0<br/>Documentation foundation"] --> P1["Phase 1<br/>Scaffolding + dev env"]
    P1 --> P2["Phase 2<br/>Identity, tenancy,<br/>RBAC, audit"]
    P2 --> P3["Phase 3<br/>Vendor intelligence +<br/>change approvals"]
    P2 --> P4["Phase 4<br/>Evidence intake"]
    P4 --> P5["Phase 5<br/>AI extraction"]
    P3 & P5 --> P6["Phase 6<br/>Risk engine +<br/>payment review"]
    P6 --> P7["Phase 7<br/>Incident response"]
    P7 --> P8["Phase 8<br/>P0 integration +<br/>demo hardening"]
    P8 --> P9["Phase 9<br/>P1 features"]
    P9 --> P10["Phase 10<br/>P2 features"]
```

## Phases

| Phase | Scope | Priority | Key deliverables | Depends on | Status |
|---|---|---|---|---|---|
| 0 | Documentation & project foundation | — | All docs, Git on `main`, conventions | — | **Implemented** (2026-11-28) |
| 1 | Repository scaffolding & dev environment | P0 | Cargo workspace (`netra-server`, `netra-cli`), config, tracing, errors, health endpoints, graceful shutdown, SQLx pool + migrations, Compose PostgreSQL, `.env.example`, Next.js + shadcn/ui skeleton, MV3 extension skeleton, CLI skeleton, tests. *Not done:* CI | — | **Implemented** (2026-11-28) |
| 2 | Identity, tenancy, RBAC, audit | P0 | users, businesses, memberships, invitations, sessions, CSRF, rate limits, RBAC gate, DB role separation, RLS + tests, audit_logs, web sign-in and workspaces. *Deferred:* email verification, TOTP MFA, security_events, member removal and role change | 1 | **Implemented** (2026-11-28) |
| 3 | Vendor Intelligence + change approvals | P0 | vendors, identifiers, versioned payment methods (encrypted), change requests, verifications, maker–checker, history UI | 2 | Proposed |
| 4 | Evidence intake | P0 | upload API/UI, validation, hashing, object storage, malware scan, job queue, processing status, sandbox design | 2 | Proposed |
| 5 | AI evidence extraction | P0 | EML/PDF/image/URL extractors, OCR, LLM trait + first provider, schemas, validation, entity storage; resolve OD-01, OD-05, OD-06 | 4 | Proposed |
| 6 | Risk engine + payment review | P0 | rule catalogue, AI signals, combiner, explanations UI; invoices, transactions, payment risk checks, approvals | 3, 5 | Proposed |
| 7 | Incident response | P0 | incidents, timeline, evidence/entity links, response checklist | 6 | Proposed |
| 8 | P0 integration & demo hardening | P0 | dashboard, notifications, demo seed data, E2E tests for demo scenario, security test suites green | 7 | Proposed |
| 9 | P1 features | P1 | interactive graph (Petgraph APIs + UI), QR analysis, browser extension, two-person approval policies, incident report/export, API tokens, risk rule configuration | 8 | Proposed |
| 10 | P2 features | P2 | audio transcription, ML anomaly detection, CLI bulk scanner, external reputation integrations, privacy-preserving shared intelligence | 9 | Deferred |

## Milestones

| Milestone | Definition | Target |
|---|---|---|
| M0 — Foundation | Phase 0 complete | 2026-11-28 ✔ |
| M1 — Walking skeleton | API + DB + all three client skeletons running locally, health checks, local quality gates (CI deferred) | 2026-11-28 ✔ |
| M2 — Secure workspace | Phase 2 complete with tenant-isolation tests passing | 2026-11-28 ✔ (MFA and email verification deferred) |
| M3 — Core detection demo | Phases 3–6: upload suspicious email → explainable risk vs vendor records | TBD |
| M4 — P0 complete | Phases 7–8; full demo scenario E2E | TBD |
| M5 — P1 complete | Phase 9 | TBD |

Hackathon deadline: about 6–7 days from 2026-11-28 (D-017). See the schedule below.

## Hackathon schedule (Proposed, 2026-11-28)

Goal: a demonstrable P0 flow (the [DEMO_PLAN.md](DEMO_PLAN.md) S1 scenario end to end) with all three interfaces
connected to one backend. Each day ends with green checks and an updated CONTEXT.md.

| Day | Date | Focus | Key outcomes |
|---|---|---|---|
| 1 | 2026-11-28 | Phase 1 foundation | ✅ Done: see CONTEXT.md |
| 2 | 2026-11-28 → 29 | Phase 2: identity and tenancy ✅ Done | Migrations for users, businesses, memberships, sessions, audit_logs. Argon2id register/login/logout, server-side sessions + CSRF, RBAC helper, RLS with `SET LOCAL` tenant context, cross-tenant tests, web login/register and workspace screens |
| 3 | 2026-11-29 | Phase 3: vendor intelligence ✅ Done | Vendors, contacts, domains, encrypted versioned payment methods, maker-checker change requests (3 people), payment history, business-context rules on Message check and evidence, vendor UI and approval inbox, live demo 40/40. MFA still deferred. **Not done:** approval policies (VI-09), CSV import (VI-12), CLI vendor commands (CLI has no auth) |
| 4 | 2026-12-01 | Phases 4–5: evidence and extraction (NETRA-BEC not required) | Upload (EML, text, URL, PDF, image), SHA-256, private storage, deterministic EML/PDF-text/URL extraction, LLM extraction behind a trait (**needs OD-01**) |
| 5 | 2026-12-02 | Phase 6: risk engine and payments | Core rules (R-DOM, R-PAY, R-INV), bounded AI signals, explainable result UI, payment review. Extension: submit selection/URL. CLI: `analyze url`/`analyze file` |
| 6 | 2026-12-03 | Phase 7 and demo | Incidents and timeline, minimal graph view, demo seed data, demo-scenario E2E |
| 7 | 2026-12-04 | Hardening | Security test pass, docs, demo rehearsal, buffer |

**Scope tension to resolve with the owner:** the brief ranks the extension as P1 and the CLI as P2, but D-017 keeps
all three interfaces in the prototype. The plan builds *thin* client features (submit and view results) on top of
P0 backend work, without displacing P0. Several security items in the full design will probably need a simplified
prototype version within 7 days. Each simplification must be recorded in CONTEXT.md, not silently dropped. Candidates:
malware scanning (ClamAV), the parsing sandbox, object storage (local filesystem vs MinIO), and MFA enforcement.

## AI model tracks (D-029)

Offline work in `ml/` (Python offline only, D-016). Design and results:
[AI_ML_DESIGN.md §7](AI_ML_DESIGN.md#7-own-models-two-track-strategy-d-029-supersedes-the-model-details-of-d-027).
Nothing on the hackathon's P0 critical path depends on these models.

**Track A: NETRA-BEC (mandatory custom model)**

| Step | Deliverable | Status |
|---|---|---|
| B1 | Label guide, dataset card, schema validation, scenario-level split | **Implemented** (`ml/DATASET_CARD.md`, `netra_bec/dataset.py`) |
| B2 | Synthetic dataset v0.1 → v0.2 (64 families, 2,585 records) | **Implemented** |
| B3 | Fine-tune XLM-R Base on MPS; evaluation vs untrained head, TF-IDF and majority baselines | **Implemented** (v0.2 macro-F1 0.875 non-blind; TF-IDF 0.955; legitimate false-alarm rate 42%) |
| B4 | ONNX export + tokenizer parity + ONNX Runtime consistency | **Verified** (export passed) |
| B4b | Rust `TextClassifier` contract + validation + bounded signal | **Implemented** (interface only) |
| B5a | **Blind v0.3 test set** written independently (human-written, human-reviewed labels, Hindi in Devanagari included, realistic legitimate-heavy mix) | **Next** (no more training until done, D-035) |
| B5a′ | Laya zero-shot evaluation | **Done**: not adopted (D-032) |
| G1 | Task reformulation (intent + indicators; context in Rust) | **Done** (D-036) |
| G2 | NFMD Gold tooling, guidelines, protocol, 318 drafts | **Done** (D-038) |
| G3 | Human annotation of the pool (≥2 annotators + adjudicator; OD-23) | **Next: needs people** |
| G4 | Human-written blind test (120–180), double review, seal | Needs people |
| G5 | Baselines + multi-task candidate on reviewed train/val; one blind evaluation | After G3–G4 |
| L1 | Laya shadow worker + flag + contracts | **Done** (D-037); backend client after the evidence pipeline |
| B5b | Choose NETRA-BEC vs TF-IDF vs ensemble on blind v0.3 (OD-22) | Proposed |
| B6 | Rust inference via `ort` + `tokenizers` (OD-21), wired into the risk engine as `M-BEC-*` factors, with a model card | Proposed (after B5) |

**Track B: NETRA-Vision (optional experiment)**

| Step | Deliverable | Status |
|---|---|---|
| V1 | MLX-VLM compatibility, licence check, memory check | **Done** (Qwen3.5-2B chosen, D-031) |
| V2 | Base-model evaluation on synthetic test images | **Done** (all fields correct 66.7% on 12 images) |
| V3 | 100-iteration LoRA smoke run + adapter evaluation | **Done**: 60-image paired benchmark; overall better (p<0.001) but account digits worse (D-033) |
| V4 | Any further vision work | Only after P0 is complete |

## Priority mapping (from project brief)

- **P0:** authentication & workspace, vendor management, verified payment details, evidence upload, email/PDF/image/URL analysis, AI extraction, context-aware risk engine, vendor comparison, explainable results, incident creation & timelines, human review of payment changes, audit logging, multi-tenant isolation.
- **P1:** interactive threat graph, QR analysis, browser extension, two-person approval, downloadable incident reports.
- **P2:** audio transcription, ML anomaly detection, CLI bulk scanner, privacy-preserving shared intelligence, external reputation integrations.

## ML milestone status (2026-11-29)

**Done:**
- NETRA-BEC 0.3.2 trained, evaluated, exported and served (advisory).
- Document worker with OCR, QR and field candidates.
- Evidence endpoint and UI.
- Live E2E.

**Next:**
- human gold (OD-23);
- shared IndicBERT v2;
- Hindi/Hinglish suspicious-message data;
- Vendor Intelligence (Day 3), so business-context checks can run.
