# API Specification

> **Status:** Draft contract. **Implemented:** health endpoints (Day 1) and the identity and workspace API (Day 2):
> register, login, logout, me, businesses, members, invitations, invitation acceptance, business audit log (§0).
> Every other endpoint is **Planned**.
> Conventions are Proposed (P-001).
> When an endpoint is implemented, mark it `Implemented` in the tables below in the same task and make
> sure request/response examples match the code. A machine-readable OpenAPI document is planned
> once the first endpoints exist (generation approach to be decided).

## 0. Implemented endpoints

Health endpoints sit at the **root**, outside `/api/v1` (D-023). They are unauthenticated, are not rate-limited
yet, and expose no internal error details.

### `GET /health/live`: Implemented

Confirms the process is running and serving HTTP. Never touches dependencies.

| Status | When |
|---|---|
| `200 OK` | Always, while the process is serving |

```json
{ "status": "ok", "service": "netra-server", "version": "0.1.0" }
```

### `GET /health/ready`: Implemented

Confirms the service can do useful work. Today that means the database answers `SELECT 1` within 2 seconds.

| Status | Body `status` | When |
|---|---|---|
| `200 OK` | `ready` | All checks up |
| `503 Service Unavailable` | `not_ready` | Any check down (for example, PostgreSQL unreachable) |

```json
{ "status": "ready", "service": "netra-server", "version": "0.1.0", "checks": { "database": "up" } }
```
```json
{ "status": "not_ready", "service": "netra-server", "version": "0.1.0", "checks": { "database": "down" } }
```

### Cross-cutting behaviour: Implemented

- Every response carries `x-request-id`. A client-supplied `x-request-id` is kept; otherwise the server generates a UUID.
- Unknown routes return `404` with `application/problem+json`:
  `{"type":"https://netra.invalid/problems/not-found","title":"Resource not found","status":404}`.
- Requests that exceed `NETRA_REQUEST_TIMEOUT_SECS` (default 30) return `408`. This is configured but not yet covered by a test.
- Not yet implemented: `request_id`/`instance`/`detail` fields in problem bodies, CORS, rate limiting, authentication.

Everything else above is verified by `crates/netra-server/tests/health.rs` and by manual curl runs (see CONTEXT.md).

### Identity and workspace API: Implemented (Day 2)

All under `/api/v1`. JSON bodies are capped at 64 KiB and reject unknown fields (`422`), which blocks smuggling
fields such as `role`. Every protected endpoint validates the session on each request.

| Method | Path | Auth | Permission | Success | Notes |
|---|---|---|---|---|---|
| POST | `/auth/register` | none (Origin checked) | — | `201` + session cookie | Optional `business` creates a workspace with the caller as `owner`. Duplicate email → `409`. Rate-limited per client |
| POST | `/auth/login` | none (Origin checked) | — | `200` + new session cookie | Wrong email or password → identical `401`. Revokes any session cookie presented (rotation). Rate-limited per client and per email |
| POST | `/auth/logout` | session + CSRF | — | `204`, cookie cleared | Revokes the session server-side |
| GET | `/auth/me` | session | — | `200` | User, active memberships with roles, `csrf_token`, `session_expires_at` |
| POST | `/businesses` | session + CSRF | any user | `201` | Caller becomes `owner` |
| GET | `/businesses` | session | any user | `200` | `{ "businesses": [membership…] }`, only the caller's active memberships |
| GET | `/businesses/{business_id}` | session | ViewBusiness (all roles) | `200` | Business plus the caller's `role` |
| GET | `/businesses/{business_id}/members` | session | ViewMembers (owner, admin) | `200` | `{ "members": [...] }` (no password data) |
| POST | `/businesses/{business_id}/invitations` | session + CSRF | ManageMembers (owner, admin) | `201` | `{email, role}`. `role ∈ {admin, finance_operator, approver_auditor}`; `owner` → `403`. Existing member or pending invite → `409`. `development_token` is returned **only when `NETRA_ENV=development`** |
| POST | `/invitations/accept` | session + CSRF | token holder whose email matches | `200` | `{token}` → membership. Invalid, expired, used or wrong-email tokens → `404` |
| GET | `/businesses/{business_id}/audit-logs` | session | ViewAuditLogs (owner, admin, approver_auditor) | `200` | Latest 100 events of that business |

**Authorization outcomes:** not a member (or the business does not exist) → `404`, never `403`, so IDs cannot be
probed. Member without the permission → `403`. Malformed UUID → `400`. Missing, expired, idle or revoked session →
`401`. Missing or wrong CSRF token, or a disallowed `Origin`, → `403`. Too many attempts → `429` with `Retry-After`.

**Session response** (register, login, me):
```json
{
  "user": { "id": "019…", "name": "Priya Nair", "email": "priya@kaveri.example", "account_status": "active",
            "email_verified_at": null, "last_login_at": "2026-11-28T14:50:00Z", "created_at": "2026-11-28T14:49:58Z" },
  "memberships": [ { "business_id": "019…", "business_name": "Kaveri Precision Works", "business_type": "private_limited",
                     "role": "owner", "status": "active", "joined_at": "2026-11-28T14:49:58Z" } ],
  "csrf_token": "64 hex characters",
  "session_expires_at": "2026-11-29T02:49:58Z"
}
```
The session token itself appears only in `Set-Cookie` and never in a body. Responses carry `Cache-Control: no-store`.

**Register request:**
```json
{ "name": "Priya Nair", "email": "priya@kaveri.example", "password": "a long passphrase here",
  "business": { "business_name": "Kaveri Precision Works", "business_type": "private_limited" } }
```
Validation: name 1–100 chars; email normalised (trim + lowercase) with a structural check; password 12–128
characters, no composition rules, must not equal the email; business name 2–200 chars; `business_type` one of
`sole_proprietorship`, `partnership`, `llp`, `private_limited`, `public_limited`, `other` (default `other`).

Verified by `crates/netra-server/tests/{auth_api,business_api,db_security}.rs`, curl through the Next.js proxy, and a
browser E2E run (see CONTEXT.md).

### Vendor Intelligence API: Implemented (Day 3, 2026-11-29; D-045–D-047)

All routes are under `/api/v1/businesses/{business_id}`.
- **Auth:** session cookie + CSRF + Origin on writes; `businesses::authorize` + RLS on every request. Another business's IDs give `404`.
- **Requests:** JSON bodies use `deny_unknown_fields`; unknown query parameters are rejected (`422`).
- **Errors:** RFC 9457. `409` covers duplicates, stale `row_version` and illegal state; `403` covers role or four-eyes violations;
  `503` means the encryption keys are not configured.
- **Pagination:** `limit` (1–100, default 50) and `offset`.
- **Roles:** O = owner, A = admin, F = finance_operator, R = approver_auditor. "Verify" = `VerifyVendorChanges` (O A R);
  "Manage" = `ManageVendors` (O A F).

| Method | Path | Who | Notes |
|---|---|---|---|
| GET | `/vendors?q=&status=&verification=needs_verification\|verified&limit=&offset=` | all | search name/code/GSTIN; LIKE wildcards escaped |
| POST | `/vendors` | Manage | GSTIN format + checksum → `format_validated`; GSTIN/code `409`; same legal name `409` unless `confirm_not_duplicate` |
| GET | `/vendor-summary` | all | counts from the database |
| GET/PATCH | `/vendors/{vendor_id}` | all / Manage | PATCH needs `row_version`; changing GSTIN drops internal verification |
| POST | `/vendors/{vendor_id}/status` | suspend: Manage or Verify (reason required); lift suspension: Verify; active↔inactive: Manage | `row_version` |
| POST | `/vendors/{vendor_id}/onboarding/complete` | Verify, ≠ creator | `method`, `gstin_internally_verified` |
| GET | `/vendors/{vendor_id}/activity` | all | vendor audit events (sanitised) |
| GET | `/vendors/{vendor_id}/verification-events` | all | attestation log |
| GET/POST | `/vendors/{vendor_id}/contacts` | all / Manage | email or phone, normalised, starts `unverified` |
| POST | `/vendors/{vendor_id}/contacts/{id}/verify` | Verify, ≠ creator | `method`, `notes`, optional `review_due_at` |
| POST | `/vendors/{vendor_id}/contacts/{id}/status` | revoke/reject: Manage or Verify | logical removal; history kept |
| GET/POST | `/vendors/{vendor_id}/domains` | all / Manage | IDN → punycode; public mail domains and suffixes refused |
| POST | `/vendors/{vendor_id}/domains/{id}/verify` and `/status` | as contacts | |
| GET | `/vendors/{vendor_id}/payment-methods` | all | all versions, **masked**; never ciphertext or fingerprints |
| POST | `/vendors/{vendor_id}/payment-methods/{id}/revoke` | Manage or Verify | active → revoked |
| GET/POST | `/vendors/{vendor_id}/payment-change-requests` | all / Manage | POST: `change_type`, `previous_payment_method_id`, `method_type`, `beneficiary_name`, `ifsc` + `account_number` or `upi_id`, `reason`, `request_channel`, `evidence_sha256`. Response may carry `warnings` (`matches_previously_rejected_details`, `beneficiary_active_for_another_vendor`) |
| GET | `/payment-change-requests?status=open\|verification_pending\|awaiting_approval\|closed\|all` | all | approval inbox; each item has `viewer` hints and a `disclaimer` |
| GET | `/payment-change-requests/{id}` | all | |
| POST | `/payment-change-requests/{id}/verify` | Verify, ≠ requester | `method`, `trusted_contact_id` (verified **before** the request), `confirmed_account_number` / `confirmed_upi_id` (must match the encrypted proposal), `row_version` |
| POST | `/payment-change-requests/{id}/approve` | Verify, ≠ requester, ≠ verifier | atomic activate + supersede; replay `409` |
| POST | `/payment-change-requests/{id}/reject` | Verify, ≠ requester | `reason`, `row_version`; active method untouched |
| POST | `/payment-change-requests/{id}/cancel` | requester only | |
| GET/POST | `/vendors/{vendor_id}/payment-records?invoice=&include_history=` | all / `RecordPayments` (O A F) | integer `amount_minor`; duplicate invoice `409` unless `confirm_duplicate_invoice`; pending/rejected methods cannot be referenced; transaction reference stored masked |
| GET | `/vendors/{vendor_id}/payment-records/{id}` | all | |
| POST | `/vendors/{vendor_id}/payment-records/{id}/verify` | Verify, ≠ creator | |
| POST | `/vendors/{vendor_id}/payment-records/{id}/correct` and `/void` | `RecordPayments`; a verified record also needs Verify | correction body `{correction_reason, record: {…}}`; the original is kept as `corrected` |

There is **no** endpoint that edits or reveals payment details. Tests: `tests/vendor_api.rs` (8), `tests/vendor_db_security.rs` (3).

### `POST /api/v1/businesses/{business_id}/advisory/message`: Implemented (2026-11-29, advisory only)

Runs one message through NETRA's own trained model (NETRA-BEC 0.3.0) via the private inference worker and
returns its **advisory** predictions. Nothing is persisted except an audit event (`model_advisory.requested`,
with model version, outcome, predicted labels and input length, **never** the message content).

- Auth: session cookie + `X-CSRF-Token` + allowed Origin; membership and `UploadEvidence` (every role) via
  `businesses::authorize`; another business's ID returns `404`.
- Request (`application/json`, unknown fields rejected): `body` (required, 1–20000 chars), optional `subject`
  (≤ 500), `from_name` (≤ 200), `from_address` / `reply_to` (≤ 320, must contain `@`), and (Day 3) `vendor_id`
  (the registered vendor the message claims to come from; another business's vendor yields `422 vendor_id not_found`).
  `422` on invalid input.
- `503 dependency-unavailable` when the worker is disabled, unreachable, busy or times out. `500` when the
  worker's response fails validation. **No prediction is ever invented.**

```json
{
  "model_advisory": {
    "request_id": "0193…", "authoritative": false,
    "model": { "id": "netra-bec", "version": "0.3.0", "registry_status": "evaluated", "onnx_sha256": "…",
               "backbone": "FacebookAI/xlm-roberta-base@e73636d…", "preprocessing": "netra-text-1" },
    "phishing": { "label": "phishing", "score": 0.97, "threshold": 0.61, "threshold_basis": "…",
                  "calibrated_probability": false, "near_threshold": false },
    "intent": { "label": "supplier_bank_detail_change", "probability": 0.88,
                "alternatives": [ { "label": "invoice_submission", "probability": 0.05 } ], "low_confidence": false },
    "indicators": [ { "label": "supplier_impersonation", "probability": 0.12, "threshold": 0.5, "present": false } ],
    "explanation": { "method": "sentence_occlusion", "sentences": [ { "sentence_index": 0, "excerpt": "…",
                     "phishing_delta": 0.21, "intent_delta": 0.04 } ] },
    "limitations": [ "Advisory model signal only…" ], "worker_timing_ms": 180
  },
  "business_context": {
    "status": "evaluated", "outcome": "requires_verification",
    "summary": "Requires verification. The payment instructions differ from the vendor's currently approved payment method and the sender identity could not be matched to the verified supplier record.",
    "vendor": { "id": "0193…", "display_name": "Acme Steel", "legal_name": "…", "status": "active",
                "onboarding_status": "completed", "match_basis": ["lookalike_sender_domain"] },
    "candidate_vendors": [], "sender": "accounts@acmesteel-payments.example", "sender_domain": "acmesteel-payments.example",
    "sender_result": "sender_domain_mismatch",
    "active_payment_methods": [ { "id": "…", "method_type": "bank_account", "display_masked": "XXXXXXXX3333",
                                  "ifsc": "TEST0123456", "beneficiary_name": "…", "version": 1, "status": "active" } ],
    "proposed_payment_details": [ { "kind": "bank_account", "display": "XXXXXXXX7777", "source": "message_text",
                                    "evidence_ref": "message body", "needs_manual_confirmation": false, "comparison": "differs" } ],
    "invoice_references": ["INV-2026-0042"], "amounts_minor": [45000000], "recorded_payment_count": 1,
    "findings": [ { "code": "payment_detail_change_detected", "category": "payment", "severity": "high",
                    "status": "requires_verification", "explanation": "Account XXXXXXXX7777 differs from …",
                    "evidence_ref": "message body", "vendor_id": "…", "payment_method_id": "…",
                    "source": "deterministic_rule", "requires_human_verification": true,
                    "context_anomaly": "unverified_payment_method_change" } ],
    "context_anomalies": [ { "anomaly": "duplicate_invoice", "value": "absent" } ],
    "missing_information": ["At least 5 recorded payments to Acme Steel (found 1)."],
    "recommended_next_steps": ["Do not pay to new or changed details until …"],
    "model_signals_used_in_outcome": false, "basis": "Deterministic comparison … Not a fraud probability …"
  },
  "risk_assessment": { "status": "rules_only", "outcome": "requires_verification", "explanation": "…",
                       "model_signals_used": false, "note": "… NETRA does not approve or block payments." }
}
```
**Business context (Day 3, D-047).** `outcome` is `requires_verification`, `no_discrepancy_found` or `insufficient_context`.
It is never a probability, and missing records never produce a clean result.
- **Finding codes:**
  - identity: `verified_sender_match`, `sender_registered_unverified`, `sender_matches_withdrawn_record`, `sender_domain_mismatch`,
    `sender_not_registered`, `insufficient_sender_information`, `reply_to_mismatch`, `vendor_not_identified`, `ambiguous_vendor_match`;
  - vendor: `vendor_suspended`, `vendor_inactive`, `vendor_onboarding_incomplete`;
  - payment: `payment_details_match_active_version`, `payment_detail_change_detected`, `proposed_beneficiary_unverified`,
    `payment_method_pending_approval`, `payment_method_rejected`, `payment_details_match_retired_version`,
    `beneficiary_registered_to_other_vendor`, `beneficiary_name_differs`, `payment_method_history_unavailable`,
    `critical_fields_need_manual_confirmation`, `payment_change_mentioned_without_details`, `payment_change_request_open`;
  - invoice and amount: `duplicate_invoice_reference`, `insufficient_history`, `amount_unusual_for_vendor`,
    `amount_within_recorded_range`, `gstin_matches_vendor_record`, `invoice_gstin_mismatch`;
  - model (informational only): `model_suggests_payment_change`, `model_did_not_flag_change`.
- **Masking:** full account numbers and UPI IDs never appear. Numbers found in text are fingerprinted in memory and discarded.
- **Before Day 3:** `business_context` was always `not_available`, and `risk_assessment` was always `not_computed`.
`indicators` always lists all 11 taxonomy-v2 indicators in order. The backend re-validates the worker
response: schema version, request ID, registered model version, label vocabularies, probability ranges, and
consistency between labels and thresholds. Verified by `crates/netra-server/tests/model_advisory.rs` (mock
worker) and the end-to-end demo with the real model (CONTEXT.md).

### `POST /api/v1/businesses/{business_id}/advisory/evidence`: Implemented (2026-11-29, advisory only)

Multipart upload (`file`, optional `languages` = `en` | `hi` | `en,hi`, optional `vendor_id` (Day 3); other fields are rejected).
The response's `business_context` / `risk_assessment` follow the message endpoint above. Masked OCR account candidates are compared
by last four digits and length; OCR text is fingerprinted in memory. Document-sourced details always carry
`critical_fields_need_manual_confirmation`. The route has
its own 15 MiB body limit; the global JSON limit stays 64 KiB.

- **Accepted types:** PDF, PNG, JPEG, WEBP and `.eml`, detected by **file signature** (`422 unsupported_type`
  otherwise).
- **Flow:**
  1. Authorise with `UploadEvidence` in a short transaction.
  2. Compute the SHA-256.
  3. The document worker (D-043) extracts text and candidates.
  4. NETRA-BEC runs on the extracted text: EML headers + body, or the document text.
  5. A separate transaction records the audit event `evidence_advisory.requested`. It holds the hash, detected
     type, outcome and model version, **never content or field values**.
- **Response:**
  - `evidence {sha256, bytes, detected_type, filename}`;
  - `document` (`netra.doc.v1`): pages with source (`native_text` | `ocr` | `email_body`), lines with
    bbox/confidence, QR codes, `field_candidates` (each with page, bbox, source, engine, confidence,
    `verification_status`), tables, `urls` (`fetched: false`), status;
  - `model_advisory` = `{status: ok, advisory}` | `{status: no_text}` | `{status: unavailable}`;
  - `business_context` = `not_available`;
  - `risk_assessment` = `not_computed`.
- **Errors:**
  - `422` for corrupt, encrypted, empty, over-20-page or unsupported documents;
  - `503` when the document worker is disabled or down;
  - `500` when a worker response fails validation (e.g. an unmasked account number, an unknown field, a
    "verified" claim or a hash mismatch).
  - Nothing is ever fabricated.

Verified by `crates/netra-server/tests/evidence_advisory.rs` (mock workers) and the live browser E2E
`web/e2e/evidence-e2e.mjs` (real workers, 16/16 checks).


## 1. Conventions

| Topic | Convention |
|---|---|
| Base path | `/api/v1` |
| Format | JSON (`application/json`), UTF-8; uploads `multipart/form-data` |
| Field naming | `snake_case` |
| IDs | UUID strings |
| Timestamps | RFC 3339 UTC, e.g. `2026-11-28T13:19:00Z` |
| Money | `{ "amount_minor": 12500050, "currency": "INR" }` — never floats |
| Tenancy | Business-scoped routes: `/api/v1/businesses/{business_id}/...`. The server **always** verifies membership and role; path `business_id` is never trusted on its own |
| Pagination | Cursor-based: `?limit=50&cursor=<opaque>` → `{ "data": [...], "next_cursor": "..." \| null }`; max `limit` 100 |
| Idempotency | `Idempotency-Key` header supported on create endpoints that have side effects (uploads, change requests, approvals) |
| Request ID | Server returns `X-Request-Id`; included in error bodies and logs |
| Versioning | Breaking changes require `/api/v2`; additive changes allowed in v1 |
| Rate limiting | `429` with `Retry-After`; stricter limits on auth endpoints |
| Async work | Long processing returns `202 Accepted` with a resource whose `processing_status` can be polled |

## 2. Authentication

| Client | Mechanism | Status |
|---|---|---|
| Web app | Server-side session. Cookie `netra_session` (local HTTP development) or `__Host-netra_session` (`Secure`, required in production); always `HttpOnly; SameSite=Lax; Path=/`. State-changing requests need `X-CSRF-Token` (from the session response) and, when an `Origin` header is present, an exact match against `NETRA_ALLOWED_ORIGINS` | **Implemented** |
| Browser extension (P1) | OAuth 2.0 Authorization Code + PKCE via `chrome.identity.launchWebAuthFlow` → short-lived, scoped bearer token held by the service worker (P-016) | Designed only |
| CLI (P2) | Personal access token with scopes and expiry, sent as `Authorization: Bearer` (P-016) | Designed only |

Bearer-token requests will not be cookie-authenticated, so CSRF does not apply to them. There is still no CORS
layer: the web app reaches the API same-origin through the Next.js rewrite.

## 3. Errors — RFC 9457 Problem Details

```json
{
  "type": "https://netra.invalid/problems/validation-error",
  "title": "Validation failed",
  "status": 422,
  "detail": "One or more fields are invalid.",
  "instance": "/api/v1/businesses/0193.../vendors",
  "request_id": "req_01JD...",
  "errors": [{ "field": "ifsc_code", "code": "invalid_format", "message": "IFSC must match AAAA0XXXXXX" }]
}
```

| Status | `type` slug | When |
|---|---|---|
| 400 | `bad-request` | Malformed JSON / parameters |
| 401 | `unauthenticated` | Missing/expired session or token |
| 403 | `forbidden` | Authenticated but lacking role/membership, or CSRF failure |
| 404 | `not-found` | Resource absent **or belongs to another business** (never reveal existence) |
| 409 | `conflict` | State conflict (e.g. change request already resolved, self-approval) |
| 413 | `payload-too-large` | Upload exceeds limit |
| 415 | `unsupported-media-type` | File type not allowed |
| 422 | `validation-error` | Field validation failure |
| 429 | `rate-limited` | Too many requests |
| 500 | `internal` | Unexpected error (no internals leaked) |
| 503 | `dependency-unavailable` | Upstream (LLM, scanner) unavailable |

The `netra.invalid` host is a placeholder until a real documentation domain exists.

## 4. Endpoint inventory

Status for every endpoint below is **Planned** unless marked otherwise. Role abbreviations: O owner, A admin, F finance_operator, R approver_auditor.

### 4.1 Auth and account
| Method | Path | Roles | Notes | Priority |
|---|---|---|---|---|
| POST | `/auth/register` | public | see §0; **Implemented** | P0 |
| POST | `/auth/login` | public | see §0; **Implemented** (MFA step not yet) | P0 |
| POST | `/auth/logout` | session | **Implemented** | P0 |
| GET | `/auth/me` | session | replaces the planned `/auth/session`; **Implemented** | P0 |
| POST | `/auth/verify-email` | public | Planned (deferred: no email delivery) | P0 |
| POST | `/auth/mfa/verify` | partial session | Planned (TOTP deferred) | P0 |
| POST | `/auth/password/forgot`, `/auth/password/reset` | public | Planned (needs email) | P0 |
| POST | `/me/mfa/totp/setup`, `/me/mfa/totp/confirm`, DELETE `/me/mfa/totp` | session | Planned | P0 |
| GET/POST/DELETE | `/me/api-tokens` | session | Planned (P-016) | P1 |

### 4.2 Businesses and members
| Method | Path | Roles | Priority | Status |
|---|---|---|---|---|
| POST | `/businesses` | any signed-in user (becomes owner) | P0 | **Implemented** |
| GET | `/businesses` | any signed-in user | P0 | **Implemented** |
| GET | `/businesses/{business_id}` | O A F R | P0 | **Implemented** |
| PATCH | `/businesses/{business_id}` | O (business settings) | P0 | Planned |
| GET | `/businesses/{business_id}/members` | O A | P0 | **Implemented** |
| PATCH/DELETE | `/businesses/{business_id}/members/{membership_id}` | O A (never to/from owner) | P0 | Planned |
| POST | `/businesses/{business_id}/invitations` | O A | P0 | **Implemented** |
| POST | `/invitations/accept` | signed-in user with matching email | P0 | **Implemented** |
| GET | `/businesses/{business_id}/audit-logs` | O A R | P0 | **Implemented** |

### 4.3 Vendors (Module 1)
**Implemented Day 3**: see [§0 Vendor Intelligence API](#vendor-intelligence-api-implemented-day-3-2026-11-29-d-045d-047). The originally planned `identifiers` / `change-requests` / `verifications` routes were replaced by contacts, domains and `payment-change-requests` (verify/approve/reject/cancel). There is intentionally **no** endpoint that edits payment-method details in place.

### 4.4 Evidence and extraction (Modules 2–3)
| Method | Path | Roles | Notes | Priority |
|---|---|---|---|---|
| POST | `/businesses/{business_id}/evidence` | O A F R | multipart file **or** JSON `{kind, text}` / `{kind:"url", url}` → 202 | P0 |
| GET | `/businesses/{business_id}/evidence` | all | — | P0 |
| GET | `/businesses/{business_id}/evidence/{evidence_id}` | all | metadata + status | P0 |
| GET | `/businesses/{business_id}/evidence/{evidence_id}/download` | all | attachment, short-lived | P0 |
| GET | `/businesses/{business_id}/evidence/{evidence_id}/extractions` | all | — | P0 |
| POST | `/businesses/{business_id}/evidence/{evidence_id}/reprocess` | O A | — | P1 |

### 4.5 Risk (Module 4)
| Method | Path | Roles | Notes | Priority |
|---|---|---|---|---|
| GET | `/businesses/{business_id}/risk-assessments?subject_type=&subject_id=` | all | — | P0 |
| GET | `/businesses/{business_id}/risk-assessments/{id}` | all | includes factors | P0 |
| POST | `/businesses/{business_id}/risk-assessments` | O A F R | request (re)assessment of a subject → 202 | P0 |
| GET/PUT | `/businesses/{business_id}/risk-rules` | read: all · write: O A | — | P1 |

### 4.6 Graph (Module 5)
| Method | Path | Roles | Priority |
|---|---|---|---|
| GET | `/businesses/{business_id}/graph/entities?type=&q=` | all | P1 |
| GET | `/businesses/{business_id}/graph/entities/{id}/neighbourhood?depth=2` | all | P1 |
| GET | `/businesses/{business_id}/graph/paths?from=&to=` | all | P1 |

### 4.7 Payments (Module 6)
| Method | Path | Roles | Priority |
|---|---|---|---|
| GET/POST | `/businesses/{business_id}/invoices` | read: all · create: O A F | P0 |
| GET/POST | `/businesses/{business_id}/transactions` | read: all · create: O A F | P0 |
| GET | `/businesses/{business_id}/transactions/{id}` | all | P0 |
| POST | `/businesses/{business_id}/transactions/{id}/approvals` | O A R (not creator) | P0 |
| POST | `/businesses/{business_id}/transactions/{id}/mark-paid-externally` | O A F | P0 |
| GET/PUT | `/businesses/{business_id}/approval-policies` | O A | P1 |

### 4.8 Incidents (Module 7)
| Method | Path | Roles | Priority |
|---|---|---|---|
| GET/POST | `/businesses/{business_id}/incidents` | all (R: comment only) | P0 |
| GET/PATCH | `/businesses/{business_id}/incidents/{id}` | all / O A F | P0 |
| GET/POST | `/businesses/{business_id}/incidents/{id}/events` | all | P0 |
| POST | `/businesses/{business_id}/incidents/{id}/evidence` | O A F | P0 |
| POST | `/businesses/{business_id}/incidents/{id}/entities` | O A F | P0 |
| POST | `/businesses/{business_id}/incidents/{id}/exports` | O A F | P1 |
| GET | `/businesses/{business_id}/incidents/{id}/reports/{report_id}/download` | all | P1 |

### 4.9 Audit, notifications, health
| Method | Path | Roles | Priority |
|---|---|---|---|
| GET | `/businesses/{business_id}/notifications`, POST `.../{id}/read` | self | P0 |
| GET | `/health/live`, `/health/ready` (root, not under `/api/v1`; see §0) | public (no internals) | **Implemented** |

## 5. Example: evidence submission and assessment

**Request**
```http
POST /api/v1/businesses/01936f2e-.../evidence
Content-Type: multipart/form-data; boundary=...
X-CSRF-Token: ...
Idempotency-Key: 6b1f...

kind=eml
file=@bank_change_notice.eml
```

**Response `202 Accepted`**
```json
{
  "id": "01936f31-...",
  "kind": "eml",
  "original_filename": "bank_change_notice.eml",
  "detected_mime": "message/rfc822",
  "size_bytes": 48211,
  "sha256": "9f2c...e1",
  "processing_status": "scanning",
  "uploaded_at": "2026-11-28T13:19:00Z"
}
```

**Later: `GET /risk-assessments/{id}`** (illustrative synthetic output)
```json
{
  "id": "01936f35-...",
  "subject_type": "evidence",
  "subject_id": "01936f31-...",
  "classification": "critical",
  "score": 92,
  "score_note": "Composite risk score for prioritisation; not a probability of fraud.",
  "summary": "Email claims to be from Vardhan Steel Traders but comes from an unverified look-alike domain and asks for payment to a bank account that is not among the vendor's verified payment methods.",
  "recommended_action": "do_not_pay_pending_verification",
  "factors": [
    {
      "code": "R-DOM-002",
      "source_type": "rule",
      "source_ref": "R-DOM-002@1",
      "severity": "high",
      "title": "Look-alike sender domain",
      "explanation": "Sender domain vardhan-steels.example differs from verified domain vardhansteel.example by 2 edits.",
      "evidence_refs": [{ "evidence_file_id": "01936f31-...", "locator": { "header": "From" } }],
      "extraction_confidence": 1.0
    },
    {
      "code": "R-PAY-001",
      "source_type": "rule",
      "source_ref": "R-PAY-001@1",
      "severity": "critical",
      "title": "Beneficiary not verified for this vendor",
      "explanation": "Account ending 7731 (IFSC TEST0000999) does not match any verified payment method of Vardhan Steel Traders.",
      "evidence_refs": [{ "evidence_file_id": "01936f31-...", "locator": { "part": "body", "start": 412, "end": 470 } }],
      "extraction_confidence": 0.97
    },
    {
      "code": "A-URG-001",
      "source_type": "ai",
      "source_ref": "provider/model@version (OD-01)",
      "severity": "medium",
      "title": "Urgency and secrecy language",
      "explanation": "Message pressures same-day payment and asks not to call the usual contact.",
      "evidence_refs": [{ "evidence_file_id": "01936f31-...", "locator": { "part": "body", "start": 120, "end": 210 } }],
      "extraction_confidence": 0.88
    }
  ],
  "engine_version": "0.1.0",
  "rule_set_version": "2026.11.1",
  "created_at": "2026-11-28T13:19:41Z"
}
```

All values above are synthetic and illustrative; no output has been produced by a real implementation yet.
