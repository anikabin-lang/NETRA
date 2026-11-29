# ADR-0001: Rust Modular Monolith for the NETRA Backend

| Field | Value |
|---|---|
| Status | **Approved** |
| Date | 2026-11-28 |
| Deciders | Project owner (via project brief); recorded by Claude Code |
| Supersedes | — |
| Related | [SYSTEM_ARCHITECTURE.md](../SYSTEM_ARCHITECTURE.md), [DECISIONS.md](../DECISIONS.md) |

## Context

NETRA has seven product modules (Vendor Intelligence, Evidence Intake, AI Extraction, Risk Engine,
Scam Intelligence Graph, Payment Verification and Approval, Incident Response) plus identity, audit
and platform concerns. It serves three clients (web, browser extension, CLI) through one API.

The team is small, the domain model is still evolving, and the modules are tightly related: a single
risk assessment reads vendor records, evidence extractions, graph relationships and approval history,
all scoped to one tenant and protected by the same PostgreSQL Row-Level Security policies.

Constraints:

- Strong multi-tenant isolation (application authorisation **and** PostgreSQL RLS).
- Transactional consistency across modules (e.g. creating a vendor change request, its risk
  assessment and its audit log entry atomically).
- Security-sensitive file parsing that must be isolated from the main process.
- A hackathon-to-product trajectory: fast iteration now, ability to split later.

## Decision

Build the backend as a **single Rust application (modular monolith)** using Axum, Tokio and SQLx,
backed by one PostgreSQL database.

- Each product module is a Rust module (one crate, per D-019, which resolved OD-11) with a
  **public interface** (service functions/traits and DTOs) and **private internals**.
- Modules must not query each other's tables directly; they call each other's public interfaces.
  Shared cross-cutting code (DB pool, tenant context, auth extractor, error types, config, storage,
  job queue) lives in a `platform` module.
- The same binary may run in different **process roles** — e.g. `serve` (HTTP API) and `worker`
  (background evidence processing) — sharing code and database. This is still a monolith: one
  codebase, one deployable artifact, one schema.
- Untrusted document parsing may run in a **sandboxed subprocess/container** invoked by the worker
  (see OD-06). This is an isolation boundary, not a separately owned service.
- External capabilities (LLM, OCR, malware scanning, object storage, email delivery) are accessed
  through Rust traits with swappable adapters.

## Alternatives considered

| Option | Why not now |
|---|---|
| Microservices per module | Distributed transactions, duplicated tenant/RLS logic, operational overhead (service discovery, tracing, deployments) far exceeding team capacity; boundaries not yet stable. |
| Rust backend + separate Python AI service | Adds a second runtime, deployment and auth boundary. LLM providers are HTTP APIs callable from Rust via Reqwest; offline ML stays in `ml/`. Revisit only if a model needs Python-only runtime and cannot be exported to ONNX. |
| Serverless functions | Poor fit for long-running evidence processing, sandboxed parsing and DB connection pooling with RLS session context. |

## Consequences

**Positive**
- One transaction can span modules; simpler consistency and audit logging.
- One place to enforce tenant context, RLS session variables, authentication and rate limiting.
- Simple local development (`docker compose` + one binary) and deployment.

**Negative / risks**
- Module boundaries can erode. Mitigation: enforce public interfaces in code review; consider
  splitting into workspace crates so the compiler enforces visibility.
- A crash in one area affects the whole API process. Mitigation: risky parsing runs out-of-process;
  workers run separately from the HTTP role.
- Scaling is coarse-grained. Acceptable for MVP; the `serve`/`worker` split allows independent scaling.

## Revisit when

- A module needs independent scaling or a different runtime that cannot be satisfied by process roles.
- Team size grows such that independent deployment cadence is required.
- Any revision must be recorded as a new ADR that supersedes this one.
