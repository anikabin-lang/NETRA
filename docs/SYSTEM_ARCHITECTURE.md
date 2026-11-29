# System Architecture

> **Status:** Approved design. **Implemented:** the Day 1 foundation (backend skeleton, health endpoints, config,
> logging, migrations, three client skeletons) and the Day 2 identity layer (`auth`, `businesses`, `audit` modules,
> DB role separation, RLS, web sign-in). See §12. The product modules (vendors onward) are not implemented yet. Items marked *Proposed* or referencing `OD-xx` are pending decisions; see [DECISIONS.md](DECISIONS.md).

## 1. Architectural style

A **Rust modular monolith** ([ADR-0001](decisions/ADR-0001-modular-monolith.md)) with one PostgreSQL database,
private object storage, and three clients sharing one versioned HTTP API.

## 2. System context

```mermaid
flowchart LR
    U["Business users<br/>(finance, procurement, owners, admins)"]
    subgraph Clients
        W["Web app<br/>Next.js + React + TS"]
        X["Browser extension<br/>Chrome MV3 + TS"]
        C["CLI<br/>Rust + Clap"]
    end
    N["NETRA backend<br/>Rust modular monolith"]
    DB[("PostgreSQL<br/>+ RLS")]
    OS[("Private object storage<br/>evidence files")]
    LLM["Multimodal LLM provider<br/>(OD-01)"]
    AV["Malware scanner<br/>(OD-04)"]
    EM["Email delivery<br/>(OD-13)"]
    WEB["Public internet<br/>(URL analysis, SSRF-guarded)"]

    U --> W & X & C
    W & X & C -->|HTTPS /api/v1| N
    N --> DB
    N --> OS
    N --> LLM
    N --> AV
    N --> EM
    N -.->|restricted egress| WEB
```

## 3. Containers and process roles

```mermaid
flowchart TB
    subgraph Backend["netra-server (single codebase)"]
        API["serve role<br/>Axum HTTP API"]
        WK["worker role<br/>job runner"]
    end
    SB["Parser sandbox<br/>no network, resource-limited (OD-06)"]
    API -->|enqueue jobs| Q[("processing_jobs<br/>in PostgreSQL (OD-03)")]
    WK -->|claim jobs| Q
    WK -->|untrusted bytes in,<br/>JSON out| SB
    API & WK --> DB[("PostgreSQL")]
    API & WK --> OS[("Object storage")]
```

- **serve**: authentication, authorisation, CRUD, evidence upload, synchronous rule checks, read APIs.
- **worker**: malware scanning, parsing, OCR, LLM extraction, risk assessment, graph updates, report generation.
- *Implemented today:* the `serve` role only (one `netra-server` binary). The `worker` role and the sandbox are planned.
- **parser sandbox**: invoked by the worker for risky formats (PDF, images, EML attachments). Receives bytes, returns
  schema-validated JSON. No network, no DB credentials, CPU/memory/time limits.

## 4. Backend module map

All modules live in the single `netra-server` crate (D-019), under `crates/netra-server/src/modules/` (D-022).
Platform code (config, db, tenancy, errors, extractors, telemetry, router, health) sits at the crate root.
`tenancy.rs` holds the transaction-local RLS context helpers.

```mermaid
flowchart LR
    subgraph platform["platform (crate root)"]
        cfg[config] --- db[db] --- err[error] --- tel[telemetry] --- app[app router + health]
    end
    auth["auth<br/>users, sessions, MFA, API tokens"]
    businesses["businesses<br/>tenants, memberships, RLS context"]
    audit["audit<br/>audit_logs, security_events"]
    vendors["vendors<br/>(Module 1)"]
    evidence["evidence<br/>(Module 2)"]
    extraction["extraction<br/>(Module 3)"]
    risk_engine["risk_engine<br/>(Module 4)"]
    threat_graph["threat_graph<br/>(Module 5)"]
    payments["payments<br/>(Module 6)"]
    incidents["incidents<br/>(Module 7)"]

    auth --> businesses
    evidence --> extraction --> risk_engine
    risk_engine --> vendors
    risk_engine --> threat_graph
    payments --> risk_engine
    payments --> vendors
    incidents --> evidence & threat_graph & payments
    auth & businesses & vendors & payments & incidents --> audit
```

| Module (`src/modules/…`) | Owns tables | Public responsibilities | Status |
|---|---|---|---|
| `auth` | users, auth_sessions (later: mfa_*, email_verification_tokens, api_tokens) | Registration, login, sessions, CSRF, rate limits, RBAC matrix (`rbac.rs`) | **Implemented** (MFA, email verification, API tokens deferred) |
| `businesses` | businesses, business_memberships, invitations | Workspaces, invitations, and the authorization gate `access::authorize` that sets the tenant (RLS) context | **Implemented** (member removal and role change not yet) |
| `vendors` | vendors, vendor_identifiers, vendor_payment_methods, vendor_change_requests, vendor_verifications | Trusted vendor records, versioning, change requests, verification | Boundary only |
| `evidence` | evidence_files, processing_jobs | Upload, validation, hashing, storage, scanning, job dispatch | Boundary only |
| `extraction` | evidence_extractions, extracted_entities, evidence_entity_links | Parsers, OCR, LLM extraction, schema validation, entity normalisation | Boundary only |
| `risk_engine` | risk_assessments, risk_factors, risk_rule_configs | Rule engine, AI signals, scoring, explanations | Boundary only |
| `threat_graph` | threat_entities, threat_relationships | Entity resolution, relationship provenance, Petgraph queries | Boundary only |
| `payments` | invoices, transactions, payment_approvals, payment_risk_checks, approval_policies | Payment review, approvals | Boundary only |
| `incidents` | incidents, incident_events, incident_evidence, incident_entities, incident_reports | Incident lifecycle, timelines, exports | Boundary only |
| `audit` | audit_logs (later: security_events) | Append-only event recording (`audit::record`) | **Implemented** (audit_logs) |

`notifications` (in-app notifications) is planned as an additional module when first needed.

Rule: a module only reads/writes its own tables; it calls other modules' public functions otherwise.

## 5. Request lifecycle and tenant context

```mermaid
sequenceDiagram
    participant Client
    participant MW as Tower middleware
    participant H as Axum handler
    participant Svc as Module service
    participant PG as PostgreSQL

    Client->>MW: HTTPS request (cookie or bearer token)
    MW->>MW: request ID, rate limit, size limit, CORS, CSRF (cookie auth)
    MW->>MW: authenticate session/token → user_id
    MW->>H: AuthContext
    H->>Svc: verify membership(user, business_id from path) + role permission
    Svc->>PG: BEGIN, then SET LOCAL app.current_business_id and app.current_user_id
    Svc->>PG: queries (RLS enforces business_id)
    Svc->>PG: INSERT audit_logs (same transaction for sensitive actions)
    Svc->>PG: COMMIT
    H-->>Client: JSON / problem+json
```

Defence in depth: authorisation check in application code **and** RLS policies in PostgreSQL. The
application DB role is not a superuser, does not own the tables, and has no `BYPASSRLS`.

## 6. Evidence processing pipeline

```mermaid
flowchart LR
    A[Upload] --> B["Validate<br/>size, magic bytes, allow-list"]
    B --> C["SHA-256 + store<br/>private object storage"]
    C --> D["evidence_files row<br/>status=received"]
    D --> E["Malware scan"]
    E -->|infected| Q["quarantined<br/>never parsed"]
    E -->|clean| F["Deterministic parsing<br/>EML / PDF text / QR / URL"]
    F --> G["OCR / multimodal LLM<br/>(as needed)"]
    G --> H["Schema validation<br/>+ normalisation"]
    H --> I["evidence_extractions<br/>extracted_entities"]
    I --> J["Entity resolution<br/>threat_entities / relationships"]
    J --> K["Risk engine<br/>rules + AI signals (+ML)"]
    K --> L["risk_assessments<br/>risk_factors"]
    L --> M["Notify user"]
```

Details: [AI_ML_DESIGN.md](AI_ML_DESIGN.md).

## 7. Scam Intelligence Graph

- Persisted as `threat_entities` and `threat_relationships` (PostgreSQL), always scoped by `business_id`.
- For analysis, the `threat_graph` module loads a bounded subgraph (e.g. k-hop neighbourhood of an entity) into a
  `petgraph::Graph` and runs traversals (neighbourhood, shortest path, connected components).
- Every edge carries provenance (`verified_record`, `user_report`, `external_indicator`, `ai_inferred`) and
  supporting evidence references so the UI can explain "why connected".
- Sensitive values (bank account numbers) appear only as keyed fingerprints with masked display.

## 8. External integrations (all behind traits)

| Trait (proposed) | Purpose | Decision |
|---|---|---|
| `LlmProvider` | Structured extraction, contextual signals | OD-01 |
| `OcrEngine` | Text from images/scanned PDFs | OD-05 |
| `MalwareScanner` | Scan uploads | OD-04 |
| `ObjectStore` | Evidence storage | OD-02 |
| `EmailSender` | Verification and invitations | OD-13 |
| `SpeechToText` | Audio (P2) | OD-17 |
| `TextClassifier` | Any text decision model: NETRA-BEC (in-process ONNX, planned) or an optional isolated sidecar worker (e.g. Laya; evaluated, **not adopted**, D-032). Integration options in AI_ML_DESIGN §8.6 | D-029: trait + validation implemented (`risk_engine/classifier.rs`); model trained offline, ONNX export verified; runtime not wired (OD-21) |
| `UrlFetcher` | SSRF-guarded URL retrieval | Internal |

## 9. Repository layout (implemented Day 1; D-019, D-021)

```text
NETRA/
├── Cargo.toml / Cargo.lock    # Rust workspace (resolver 3)
├── rust-toolchain.toml        # Rust 1.100.1 + rustfmt + clippy
├── rustfmt.toml
├── compose.yaml               # Local PostgreSQL 18.7
├── .env.example               # Placeholder configuration (copy to .env)
├── crates/
│   ├── netra-server/          # Axum API: the modular monolith
│   │   ├── build.rs           # Rebuild when migrations change
│   │   ├── src/
│   │   │   ├── main.rs        # Binary: .env, config, telemetry, run
│   │   │   ├── lib.rs         # run(): pool, migrations, serve, graceful shutdown
│   │   │   ├── app.rs         # Router + middleware (request ID, tracing, timeout)
│   │   │   ├── config.rs      # Env config + validation, Secret type
│   │   │   ├── db.rs          # Pool, embedded migrations, ping
│   │   │   ├── error.rs       # ApiError → RFC 9457 problem+json
│   │   │   ├── health.rs      # /health/live, /health/ready
│   │   │   ├── state.rs       # AppState
│   │   │   ├── telemetry.rs   # tracing-subscriber (pretty/json)
│   │   │   └── modules/       # auth, businesses, vendors, … (boundaries)
│   │   └── tests/health.rs    # HTTP integration tests
│   └── netra-cli/             # `netra` binary (Clap + reqwest)
│       └── src/{main.rs, client.rs}
├── migrations/                # SQLx migrations (embedded in netra-server)
├── web/                       # Next.js 16 + shadcn/ui
├── extension/                 # Chrome MV3 (TypeScript, tsc build → dist/)
├── ml/                        # (planned) offline Python experiments
└── docs/
```

## 10. Configuration

Environment-based. Variables use the `NETRA_` prefix except tool-standard ones (`DATABASE_URL`, `RUST_LOG`).
`netra-server` loads `.env` when present (real environment variables take precedence), validates everything at
startup, and reports every problem at once without echoing secrets. Variables are listed in
[DEVELOPMENT_SETUP.md](DEVELOPMENT_SETUP.md#5-environment-variables).
No secrets in source code; `.env` is git-ignored.

## 11. Design rationale summary

| Choice | Rationale |
|---|---|
| Modular monolith | Transactional consistency, single tenant-enforcement point, small team |
| PostgreSQL + RLS | Proven relational integrity; database-level tenant isolation as second line of defence |
| Petgraph over SQL tables | Graph analysis without operating a graph DB (D-005) |
| Worker + sandbox | Keeps untrusted parsing and slow AI calls out of the request path |
| Provider traits | Swap LLM/OCR/storage providers without rewriting business logic |
| Rules first, AI second | Deterministic, testable, explainable core; AI adds context but cannot override safety rules |

## 12. Implementation status (updated Day 2, 2026-11-28)

| Component | Implemented | Verified by |
|---|---|---|
| Config loading and validation, `Secret` redaction | Yes | Unit tests; manual run with invalid env |
| Tracing (pretty and JSON) with request IDs in spans | Yes | Manual run |
| Middleware: `x-request-id` set and propagated, request timeout (408), HTTP trace logging | Yes | Integration tests; manual run |
| RFC 9457 errors; 404 fallback | Yes | Unit and integration tests |
| SQLx lazy pool, embedded migrations at startup (`NETRA_RUN_MIGRATIONS`) | Yes | DB integration test; manual run |
| `GET /health/live`, `GET /health/ready` | Yes | Integration tests (DB up and down); curl |
| Graceful shutdown (Ctrl+C or SIGTERM, then pool close) | Yes | Manual SIGTERM, exit code 0 |
| Identity: register/login/logout/me, sessions, CSRF, Origin, rate limits | Yes (Day 2) | `auth_api` tests; curl via proxy; browser E2E |
| Workspaces, members, invitations, business audit log, RBAC gate | Yes (Day 2) | `business_api` tests; browser E2E |
| DB role separation (`netra_migrator`/`netra_app`), RLS (ENABLE+FORCE), startup role check | Yes (Day 2) | `db_security` tests; manual superuser refusal |
| `netra-server migrate` subcommand | Yes (Day 2) | Manual run |
| `risk_engine::classifier` (legacy signal contract) + `risk_engine::contracts` (extraction, business context, multi-task BEC output, model registry, `AdoptedSignal` vs `ShadowRecord`) | Yes (types only) | 9 unit tests |
| Laya shadow worker (`ml/laya-eval/worker`) + backend flag `NETRA_LAYA_SHADOW_ENABLED` (default off) | Yes (experimental, isolated; backend client deferred) | 6 worker tests; live smoke; config tests |
| Offline ML (`ml/`): NETRA-BEC dataset, training, evaluation, ONNX export; NETRA-Vision experiment; Laya evaluation (`ml/laya-eval/`) | Yes (offline, not a service; nothing integrated) | `ml/reports/` |
| Vendor Intelligence (`modules/vendors`: vendors, contacts, domains, encrypted versioned payment methods, maker-checker change requests, payment history, `facts` interface) + `crate::crypto` | Yes (Day 3) | `vendor_api` (8) + `vendor_db_security` (3) tests, unit tests, live demo 40/40 |
| Business-context rules (`risk_engine::observe` + `business_context`) feeding both advisory endpoints | Yes (Day 3, deterministic) | Unit tests; `vendor_api`; live demo |
| Product modules (evidence storage, payments, graph, incidents) | Boundaries only | — |
| Worker role, sandbox, object storage, MFA, email verification, API tokens | No | — |
| Web: login, register, protected layout (`proxy.ts` + session provider), workspaces, workspace page, invitations, sign-out | Yes (Day 2) | Vitest; build; browser E2E (installed Chrome, 18 checks) |
| Extension: MV3 manifest, popup, service worker, on-demand content script | Yes (skeleton) | Typecheck, Vitest, build-time manifest checks. **Not yet loaded in Chrome** |
| CLI: `netra --help`, `netra health`, `ApiClient` | Yes | Unit tests; manual run against the live backend |

## 13. Client authentication architecture (extension and CLI)

The web app uses cookie sessions through the same-origin `/netra-api` proxy (implemented). The extension and CLI
will use **scoped, expiring, revocable bearer tokens**, bound to one user and one business. The extension gets them
through OAuth Authorization Code + PKCE (`chrome.identity.launchWebAuthFlow`) and holds them only in the service
worker; the CLI uses personal access tokens created in the web app. Both go through the same `authorize` gate and
RLS context. Design: [THREAT_MODEL_AND_SECURITY.md §14](THREAT_MODEL_AND_SECURITY.md#14-extension-and-cli-authentication-design-not-implemented-p-016) (P-016). Nothing is implemented yet,
and the existing extension and CLI skeletons are unchanged (they only call public health endpoints).

## 14. Model inference boundary (shadow vs authoritative)

```mermaid
flowchart LR
    EV["Extracted evidence<br/>(untrusted claims)"] --> RI
    BC[("Business context<br/>verified records, RLS")] --> RI
    AS["AdoptedSignal<br/>(only Adopted models;<br/>none today)"] --> RI
    RI["RiskInputs"] --> RA["Authoritative Rust<br/>risk assessment"]
    EV -.-> LW["Laya shadow worker<br/>private, token, no DB"]
    LW -.-> SR["ShadowRecord<br/>research only"]
    SR -. "stored beside,<br/>never an input" .- RA
```

The shadow worker is a separate process. Its output type cannot be passed to the authoritative assessment
(D-037, D-039).


## 15. NETRA-BEC inference path (advisory, 2026-11-29; D-041, D-042)

```mermaid
flowchart LR
  user[Web: Message check page] -->|session + CSRF| api[netra-server<br/>POST /businesses/:id/advisory/message]
  api -->|authorize UploadEvidence<br/>RLS transaction| db[(PostgreSQL<br/>audit_logs only)]
  api -->|Bearer token, netra.bec.v1,<br/>12 s timeout, 2 concurrent| worker[ml/netra-bec-worker<br/>Node + onnxruntime<br/>127.0.0.1:8788]
  worker -->|sha256-verified| onnx[(NETRA-BEC 0.3.0<br/>model.onnx + tokenizer)]
  api -->|ModelAdvisory advisory<br/>+ BusinessContext not_available<br/>+ RiskAssessment not_computed| user
```

- **Rust re-validates every worker response:** schema, request ID, registered model version, taxonomy labels,
  probability ranges and threshold consistency. Invalid output is a 500, a dead worker is a 503, and the backend
  never invents a prediction.
- **Types are separate.** `ModelAdvisory` (phishing, intent and indicator predictions) is distinct from
  `BusinessContextVerification` (verified records, not built yet) and from `RiskAssessment` (authoritative, not
  computed). `RiskInputs` accepts only `AdoptedSignal`, and NETRA-BEC 0.3.0 is `Evaluated`, so its output can't
  reach an authoritative decision.
- **No content logging.** The worker and the backend never log message text; the audit event records only
  metadata.
- **Runtime:** a Node process (no Python app server, AGENTS.md §3) on the same host, bound to loopback. The model
  loads in the background and `/healthz` reports `loading` / `ready` / `failed`.

### 15.1 Evidence path (2026-11-29, D-043)

```mermaid
flowchart LR
  web[Web: Evidence check] -->|multipart, CSRF| api[netra-server<br/>POST /businesses/:id/advisory/evidence]
  api -->|bytes, sha256, token,<br/>1 concurrent, 120 s| doc[ml/doc worker<br/>Python + PaddleOCR<br/>127.0.0.1:8789]
  api -->|extracted text| bec[NETRA-BEC worker :8788]
  api -->|audit: hash, type, outcome| db[(PostgreSQL)]
```

The authorising transaction is committed before OCR, and a second transaction writes the audit event. Rust
rejects worker output that:
- contains an unmasked account number;
- uses an unknown field;
- claims "verified";
- has a mismatched hash;
- claims a fetched URL.

## 16. Vendor Intelligence and business-context verification (Day 3, D-045–D-047)

```mermaid
flowchart LR
  subgraph Evidence["Message / uploaded evidence (untrusted claims)"]
    M[Pasted message or EML headers + body]
    D[Document worker: text, masked field candidates, QR]
  end
  M --> O[risk_engine::observe\nsender, accounts→HMAC fingerprints, IFSC, UPI,\nGSTIN, invoice refs, amounts, change phrases]
  D --> O
  M --> BEC[NETRA-BEC worker\nadvisory intent/indicators]
  O --> R[risk_engine::business_context\ndeterministic rules]
  F[(vendors::facts\nRLS-scoped read interface)] --> R
  BEC -. informational only .-> R
  R --> BC[business_context:\nfindings + outcome]
  R --> RA[risk_assessment: rules_only]
  BEC --> MA[model_advisory]
  subgraph VI["Vendor Intelligence (Module 1)"]
    V[vendors / contacts / domains]
    PM[vendor_payment_methods\nAES-256-GCM + HMAC, versioned]
    CR[change requests\nrequester ≠ verifier ≠ approver]
    PR[payment records]
  end
  V --> F
  PM --> F
  CR --> F
  PR --> F
```

- **Module boundary:** the risk engine reads vendor data only through `vendors::facts`. It never writes vendor data, and nothing in
  the advisory path can approve, reject or change a record.
- **How the vendor is identified (in order):**
  1. the user's explicit selection;
  2. the exact sender address or domain;
  3. a **lookalike** of a verified domain (`normalise::domain_resembles`), which identifies the claimed vendor so the sender
     mismatch can be reported;
  4. GSTIN;
  5. legal or display name;
  6. an approved payment fingerprint.

  Several candidates give `ambiguous_vendor_match`; none gives `vendor_not_identified`. Both lead to `insufficient_context`.
- **Model vs records:** model output is shown in its own section and as `source: model` findings. It never changes the outcome
  (unit-tested both ways).
- **Web:**
  - `/businesses/{id}/vendors` (dashboard + directory + add vendor);
  - `/businesses/{id}/vendors/{vendorId}` (Overview, Contacts, Domains, Payment methods, Method history, Payment changes, Payment
    history, Activity);
  - `/businesses/{id}/approvals` (approval inbox);
  - Message check shows the Business context section for both paste and upload, with an optional vendor selector.
- **Clients:** the CLI has no vendor commands because it has no authentication yet (P-016). The extension is unchanged and still
  submits only through the shared backend.

## Deployment target: Google Cloud Run (prepared, not deployed; D-048 Proposed)

One public Cloud Run service with sidecars: `web` (ingress) → `backend` → `bec-worker` / `doc-worker` on the
instance loopback; Cloud SQL for PostgreSQL; private GCS bucket for pinned, checksum-verified model artefacts;
Secret Manager. Details and owner runbook: [deploy/cloudrun/README.md](../deploy/cloudrun/README.md).
