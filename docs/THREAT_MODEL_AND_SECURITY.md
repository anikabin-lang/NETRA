# Threat Model and Security Architecture

> **Status:** Approved security requirements and design. **Implemented (Day 2):** Argon2id passwords, server-side
> sessions, CSRF and Origin checks, login rate limiting, RBAC, database role separation, PostgreSQL RLS on tenant
> tables, append-only audit log. See §13 for exactly what is and is not in place.
> Review this model whenever a new interface, integration or data type is added.

## 1. Assets

| Asset | Why it matters |
|---|---|
| Verified vendor payment details | Tampering enables payment diversion — the exact fraud NETRA exists to stop |
| Approval and verification records | Integrity of human decisions; accountability |
| Evidence files and extractions | Confidential business communications; legal value depends on integrity (hashes) |
| User credentials, sessions, MFA secrets, API tokens | Account takeover → data access and approval abuse |
| Tenant boundary | Cross-business leakage would be a critical breach |
| Audit logs | Forensic trail; must be append-only |
| Encryption keys, LLM API keys, DB credentials | Compromise undermines all other controls |

## 2. Actors

- **External fraudster** — sends crafted emails/invoices/QR codes; may embed prompt injections or malicious files in evidence.
- **Malicious or compromised insider** — legitimate user attempting to approve own change, alter vendor details, or access another business.
- **Account-takeover attacker** — stolen password/session.
- **Malicious website** — CSRF, attempts to use the extension or a logged-in session.
- **Compromised dependency / provider** — supply-chain or AI-provider data exposure.

## 3. Trust boundaries

```mermaid
flowchart LR
    subgraph Internet["Untrusted: Internet"]
        B["Browser / web app"]
        EXT["Extension"]
        CLI["CLI"]
        SITE["Arbitrary websites<br/>(URL analysis targets)"]
    end
    subgraph App["Trusted: NETRA backend"]
        API["API (serve)"]
        WK["Worker"]
    end
    subgraph Sandbox["Low trust: parser sandbox"]
        SB["PDF / image / EML parsing"]
    end
    subgraph Data["Trusted data stores"]
        PG[("PostgreSQL + RLS")]
        OS[("Object storage (private)")]
    end
    subgraph Third["Third parties"]
        LLM["LLM provider"]
        MAIL["Email provider"]
    end
    B & EXT & CLI -->|"TB1: HTTPS, auth, CSRF, rate limit"| API
    API --> PG & OS
    WK --> PG & OS
    WK -->|"TB2: bytes in, JSON out"| SB
    WK -->|"TB3: minimal data, no secrets"| LLM
    WK -->|"TB4: SSRF-guarded egress"| SITE
    API --> MAIL
```

## 4. Threats and mitigations (STRIDE-oriented)

| # | Threat | Mitigations |
|---|---|---|
| T1 | Credential stuffing / brute force | Argon2id (tuned params), rate limiting per IP + account, progressive backoff/lockout, MFA, breached-password check (optional, privacy-preserving) |
| T2 | Session hijacking | Opaque random 256-bit tokens, stored hashed; `__Host-` cookie, `HttpOnly`, `Secure`, `SameSite=Lax`; idle + absolute expiry; rotation on login/MFA; revocation on logout/password change |
| T3 | CSRF | Synchronizer token (`X-CSRF-Token`) for cookie-authenticated state changes + `Origin`/`Referer` check; `SameSite` cookies |
| T4 | Cross-tenant data access (IDOR) | Membership + role check on every request; all queries filter `business_id`; RLS `FORCE` as second layer; 404 for foreign resources; automated cross-tenant tests |
| T5 | Insider changes vendor bank details | No in-place edits; versioned methods; change requests; verifier ≠ requester; optional two-person approval; audit logs; notifications to owners |
| T6 | AI approves or legitimises a fraud | LLM has no state-changing tools; AI factors bounded; extracted data never auto-trusted; human approval mandatory |
| T7 | Prompt injection in evidence | Data/instruction separation, schema-constrained output, grounding checks, bounded influence, adversarial test corpus |
| T8 | Malicious uploads (malware, parser exploits, zip bombs, polyglots) | Allow-list by magic bytes; size limits; malware scan before parse; sandboxed parsing (no network, CPU/mem/time limits, non-root, read-only FS); decompression limits; never execute or render uploads inline; `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff` |
| T9 | SSRF via URL analysis | See §5 |
| T10 | Stored XSS via evidence content or filenames | React escaping; never `dangerouslySetInnerHTML` with evidence; strict CSP; filenames sanitised for display; HTML emails rendered as text or in a sandboxed iframe without scripts |
| T11 | SQL injection | SQLx parameterised queries only; no string-built SQL |
| T12 | Secret leakage | Env/secret manager; `.env` git-ignored; `tracing` field redaction; secret types that don't implement `Debug`/`Display` plainly; secret scanning in CI (planned) |
| T13 | Bank data exposure | AES-256-GCM application-level encryption of account numbers **and UPI IDs**; keyed per-business fingerprints for matching; masked display (last 4); keys outside DB. **Implemented Day 3 (D-045)**; production KMS open (OD-07) |
| T14 | Audit log tampering | App role has INSERT/SELECT only; optional hash chain (OD-16); logs written in the same transaction as the action |
| T15 | Extension abuse | Minimum permissions (`storage`, `activeTab`, `scripting`; `contextMenus` when added). Host permission only for the local dev API, with other HTTPS API origins requested at runtime. Acts only on explicit user action. Scoped, revocable token (planned). Content script injected on demand, never declared for all sites. Only the service worker talks to the API. It does not depend on backend CORS, because host permissions exempt it, and it accepts messages only from its own extension pages. It checks `chrome.permissions.contains` before each API call, so a missing grant is reported rather than silently failing. Runtime grants come from `chrome.permissions.request` during the Settings submit gesture, and origins outside `optional_host_permissions` are refused with a message. The content script makes no network requests. Strict extension CSP (P-009; skeleton implemented Day 1; error handling hardened 2026-11-28) |
| T16 | Denial of service | Rate limits, request body limits, upload limits, job concurrency limits, LLM call budgets per business, timeouts on all external calls |
| T17 | Data sent to AI provider is retained/used by provider | Provider selection criteria (no training on customer data, retention terms), per-business consent, minimum data (OD-01) |
| T18 | Defamation / false accusation | Provenance labels; wording rules ([AI_ML_DESIGN.md §4.5](AI_ML_DESIGN.md#45-wording-rules)); no cross-business sharing in MVP |
| T19 | Dependency compromise | Minimal dependencies; lockfiles committed; `cargo audit` / `npm audit` in CI (planned); pinned container images |

## 5. SSRF protections for URL analysis

URL analysis must never let a user make NETRA request internal resources.

1. **Static analysis first**: parse, normalise (IDNA/punycode), and analyse URLs without fetching. Fetching is optional and limited to metadata.
2. Allow only `http`/`https`, ports 80/443.
3. Resolve DNS **once**, reject private, loopback, link-local, CGNAT, multicast, reserved and cloud metadata ranges (`10/8`, `172.16/12`, `192.168/16`, `127/8`, `169.254/16`, `100.64/10`, `::1`, `fc00::/7`, `fe80::/10`, etc.), then connect to the **validated IP** (prevents DNS rebinding).
4. Re-validate every redirect hop; cap redirects (e.g. 3), total time, and response size; never send cookies or auth headers.
5. Run fetches from the worker, ideally through an egress proxy with network policy denying internal ranges.
6. Never render fetched content to users; store derived metadata only.

## 6. Isolated parsing of untrusted documents

- Parsers for PDF, images, archives and EML attachments run in a separate sandboxed process/container (OD-06): no network, non-root, read-only filesystem except a tmpfs, seccomp/AppArmor defaults, CPU/memory/time limits.
- Interface: worker streams bytes in; sandbox returns JSON validated against a schema; any crash/timeout marks the evidence `failed` with a sanitised error code.
- Prefer memory-safe Rust parsers where mature; any C-based tool (e.g. OCR engines) runs only inside the sandbox.

## 7. Authentication and session design

**Implemented (Day 2) unless marked otherwise.**

- **Passwords:** Argon2id via the RustCrypto `argon2` crate, at the OWASP minimum parameters (m = 19 MiB, t = 2,
  p = 1) with a random 16-byte salt, stored as PHC strings. Hashing runs on the blocking thread pool. Policy:
  12–128 characters, no composition rules, must not equal the email. *Deferred:* a common/breached-password check.
- **Login:** an unknown email, a wrong password, malformed input and a disabled account all return the **same**
  `401` body. Unknown emails still run a dummy Argon2 verification to reduce timing differences. Failures are audited
  with a reason code only.
- **Rate limiting (in-memory, per process):** 30 login attempts per minute per client address; 5 failed logins per
  15 minutes per email (afterwards even the correct password gets `429`); 20 registrations per hour per client
  address. *Limitation:* behind the Next.js proxy every browser shares the proxy's address, and state is not shared
  across instances (OD-20).
- **Sessions:** a 256-bit random token from the OS CSPRNG, hex-encoded, in an `HttpOnly; SameSite=Lax; Path=/` cookie.
  The cookie is `netra_session` without `Secure` only when `NETRA_COOKIE_SECURE=false` (local HTTP development), and
  `__Host-netra_session` with `Secure` otherwise. Production **refuses to start** with insecure cookies or without an
  explicit HTTPS origin allow-list. Only SHA-256(token) is stored. Every request re-validates the session: not
  revoked, not past absolute expiry (12 h), not idle more than 2 h, and account `active`. Rotation: register and login
  always issue a new token and revoke any session cookie the browser presented. Logout revokes server-side and clears
  the cookie.
- **CSRF:** cookie-authenticated `POST/PUT/PATCH/DELETE` must send `X-CSRF-Token` = SHA-256("netra-csrf-v1:" ‖ session
  token), compared in constant time. Only someone holding the HttpOnly cookie can compute it, and it is delivered in
  the session response body. In addition, an `Origin` header, when present, must exactly match `NETRA_ALLOWED_ORIGINS`.
  Login and registration also enforce `Origin` (against login CSRF). SameSite=Lax adds defence in depth.
- **Email verification:** *deferred* (no email infrastructure). `email_verified_at` stays NULL, and nothing yet
  requires verification. This deviates from PL-01 and must be closed before real users.
- **MFA (TOTP):** *deferred* to a later day. The schema design is kept in DATABASE_SCHEMA §4.1.
- **API tokens:** not implemented (see §14).

## 8. Authorisation

**Implemented (Day 2).**

- One RBAC matrix in code (`modules/auth/rbac.rs`) mirrors [PRODUCT_REQUIREMENTS.md §8](PRODUCT_REQUIREMENTS.md#8-role-permission-matrix-initial). A unit test pins every cell.
- One gate, `businesses::access::authorize(tx, session, business_id, permission)`, used by every business-scoped
  handler. It (1) relies on the validated session, (2) loads the caller's **active** membership, (3) checks the
  permission, and (4) only then sets `app.current_business_id`. A missing membership returns `404`, so business IDs
  cannot be probed (IDOR).
- Role escalation: request bodies reject unknown fields; `owner` can never be granted by invitation; only
  owner/admin can invite; there is no profile- or role-update endpoint yet. Invitations are bound to the invited
  email and are single-use.
- Defence in depth: RLS in PostgreSQL (see [DATABASE_SCHEMA.md §2](DATABASE_SCHEMA.md#2-database-roles-and-row-level-security)) confines every query to the authorised tenant even if application code had a bug.
- *Planned:* maker–checker for vendor changes and payments (Phase 3+).

## 9. Data protection

- **Encryption in transit:** HTTPS everywhere in deployment (HSTS); TLS to database and object storage in production.
- **Encryption at rest:** storage/disk encryption by provider + application-level encryption for bank account numbers and TOTP secrets.
- **Payment identifiers (implemented Day 3, D-045):**
  - **Encryption:** account numbers and UPI IDs use AES-256-GCM (`crate::crypto`) with a random 96-bit nonce per encryption, a stored
    key version and AAD binding business, vendor, payment-method row and type. A moved or tampered ciphertext fails to decrypt (tested).
  - **Fingerprints:** HMAC-SHA-256 with a separate key and a per-business subkey (tested: stable, value- and tenant-specific, never a
    plain SHA-256). Comparisons are constant-time.
  - **Keys:** from the environment only, never in the database, redacted in `Debug`, and never echoed in config errors. Missing keys
    make payment endpoints return 503; nothing is stored unencrypted.
  - **Where plaintext exists:** only while comparing a vendor's read-back during verification and during the approval integrity
    check; it is zeroised on drop.
  - **Responses and logs:** API responses, audit metadata and logs carry masked values only. Account numbers found in evidence text are
    fingerprinted in memory and discarded.
  - **Not done:** KMS / envelope encryption and a key-rotation job (OD-07, production).
- **Business-record integrity (Day 3, D-046):** payment details and payment records are immutable at the database level (triggers +
  column grants). Requester ≠ verifier ≠ approver is enforced in code and by CHECK constraints. Verification needs a contact trusted
  before the request (blocks "verify the new number with the new number"). Concurrent approvals are serialised (row lock +
  `row_version`; tested: exactly one wins).
- **Data minimisation:** only store what workflows need; mask sensitive values in UI, logs and API by default.
- **Retention:** policy to be defined (open item); evidence and audit records retained until the business deletes its workspace, subject to legal requirements.
- **Indian regulatory context:** design with the Digital Personal Data Protection Act, 2023 in mind (purpose limitation, consent for AI processing, deletion rights). Legal review is required before production use — this document is not legal advice.

## 10. HTTP security baseline

CORS allow-list (web origin only; extension origin explicitly when P1 ships), no wildcard with credentials ·
security headers (`Content-Security-Policy`, `Strict-Transport-Security`, `X-Content-Type-Options`, `Referrer-Policy`,
`Frame-Options`/`frame-ancestors`) · request body size limits · request timeouts · input validation on every DTO ·
generic error messages externally, detailed errors only in server logs (without secrets).

## 11. Secrets management

- Configuration via environment variables; production secrets from a secret manager (choice tied to OD-14).
- `.env.example` (to be created with the first runnable service) contains names and dummy values only.
- Key rotation plan for the encryption master key and fingerprint keys must exist before production (OD-07).

## 12. Security events and monitoring

Log to `security_events`: failed/successful logins, MFA failures, lockouts, CSRF rejections, rate limiting,
malware detections, authorisation denials, token creation/revocation. Structured `tracing` logs with request IDs;
no secrets or raw evidence content.

## 13. Implementation status and known limitations (Day 2, 2026-11-28)

| Control | Status | Verified by |
|---|---|---|
| Argon2id hashing, generic login errors, dummy verify | Implemented | Unit tests; `auth_api` tests |
| Sessions: hashed tokens, expiry, idle timeout, rotation, revocation | Implemented | `auth_api` tests; browser E2E |
| CSRF token + Origin allow-list | Implemented | `auth_api` tests; curl through the Next.js proxy (foreign Origin → 403) |
| Login/registration rate limiting | Implemented (in-memory) | `auth_api` test |
| RBAC matrix + central authorization gate | Implemented | Unit matrix test; `business_api` per-role tests |
| Runtime DB role restricted; server refuses privileged roles | Implemented | `db_security` tests; manual run as superuser (refused) |
| RLS on tenant tables (ENABLE + FORCE), fail-closed context | Implemented | `db_security` tests (cross-tenant SELECT/UPDATE/INSERT, no context, owner bound, pooled-connection leak) |
| Append-only audit log, sensitive-key stripping | Implemented | `db_security`, `auth_api`, `business_api` tests |
| Email verification, password reset | **Deferred** | — |
| TOTP MFA | **Deferred** | — |
| CORS layer, security headers (CSP, HSTS, …) | **Not yet** | — |
| Breached/common password check | **Not yet** | — |
| Account lockout state (`account_status = locked`) on repeated failures | **Not yet** (only rate limiting) | — |
| Shared rate-limit store, trusted proxy client IP | **Not yet** (OD-20) | — |
| Session clean-up job for expired rows | **Not yet** | — |
| `users`/`auth_sessions` under RLS | **By design no** (see DATABASE_SCHEMA §2.3) | — |

Synthetic development data only. Registration discloses already-registered emails (P-015).

## 14. Extension and CLI authentication (design, not implemented; P-016)

- **No permanent API keys.** Every token is bound to one user **and** one business, carries explicit scopes (e.g.
  `evidence:submit`, `assessments:read`), has an expiry, appears in a user-visible list and can be revoked at any
  time. Only its hash is stored (`api_tokens`).
- **Extension:** OAuth 2.0 Authorization Code with PKCE through `chrome.identity.launchWebAuthFlow`. The user signs in
  on the NETRA web origin and approves the scopes for one business. The service worker exchanges the code for a
  short-lived access token (refresh on demand) and keeps it in `chrome.storage.session` (memory, not synced). Tokens
  are **never** given to content scripts or exposed to web pages. Only the service worker calls the API. Extension
  requests use `Authorization: Bearer`, are not cookie-authenticated, and are allowed by an exact CORS rule for the
  extension's own origin.
- **CLI:** personal access tokens created in the web app (scopes, expiry of 90 days or less), passed via
  `NETRA_API_TOKEN` or a prompt, never written to logs, and shown once at creation.
- Every token-authenticated request goes through the same `authorize` gate and RLS context as browser sessions.
