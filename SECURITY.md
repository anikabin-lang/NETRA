# Security Policy

NETRA is a security product that handles business communications and payment details. Security is a core
product requirement. The full threat model is in
[docs/THREAT_MODEL_AND_SECURITY.md](docs/THREAT_MODEL_AND_SECURITY.md).

## Project status

NETRA is in the design phase. **No production deployment exists** and no application code has been written yet.
No security controls have been implemented or tested so far. This policy sets out the requirements they must meet.

## Reporting a vulnerability

- **Do not** open a public GitHub issue for security problems.
- Report privately via GitHub's **"Report a vulnerability"** (private security advisory) feature on this repository,
  if enabled, or contact the repository owner privately through GitHub.
- Include affected component, reproduction steps, impact, and any suggested fix. Do not include real personal or financial data.
- Please allow reasonable time for a fix before any disclosure. A dedicated security contact and response-time commitment will be published before any production release.

## Security principles

1. Passwords are hashed with Argon2id, never stored or logged in plaintext.
2. Secrets never appear in source code, logs or error messages.
3. Every request verifies business membership and role server-side. Client-supplied business IDs are never trusted.
4. Tenant isolation is enforced by application authorisation **and** PostgreSQL Row-Level Security.
5. Uploaded files and extracted text are untrusted. They are type-checked, size-limited, malware-scanned, parsed in isolation and never executed.
6. AI integrations are hardened against prompt injection. AI cannot approve or change financial data.
7. New payment details are never trusted automatically. Verified details are versioned, never overwritten.
8. Evidence provenance is preserved: hashes, uploader, timestamps and links from extracted facts to their sources.
9. Sensitive actions are recorded in append-only audit logs with actor and timestamp.
10. URL analysis is protected against SSRF.

## Handling sensitive data

| Data | Handling |
|---|---|
| Passwords | Argon2id hash only |
| Session / API tokens | Random, stored as hashes, shown once (API tokens) |
| TOTP secrets | Encrypted at rest |
| Bank account numbers | Application-level encryption, keyed fingerprint for matching, masked display (last 4) |
| Evidence files | Private object storage, hashed, access-controlled, downloaded as attachments only |
| Logs | Structured, with request IDs. No secrets, tokens, full account numbers or raw evidence content |

Only **synthetic data** may be used in development, tests, fixtures and demos.

## Secret management

- Configuration through environment variables. `.env` files are git-ignored; `.env.example` holds placeholder values only.
- Production secrets must come from a secret manager (to be chosen with the hosting platform).
- Encryption and fingerprint keys live outside the database and need a rotation plan before production.
- If a secret is ever committed, treat it as compromised. Rotate it at once; do not just delete the commit.

## Secure development expectations

- Follow [AGENTS.md §6](AGENTS.md#6-security-rules-non-negotiable) and [CONTRIBUTING.md](CONTRIBUTING.md).
- Parameterised SQL only; validated DTOs; RFC 9457 errors without internals.
- Secure cookies, CSRF protection, CORS allow-list, rate limiting and security headers.
- Keep dependencies minimal and audited (`cargo audit` / `npm audit` planned in CI).
- Security test suites (tenant isolation, authorisation, maker–checker, upload safety, SSRF, prompt injection) are mandatory. See [docs/TESTING_AND_QUALITY.md](docs/TESTING_AND_QUALITY.md).
- HTTPS is required in every deployed environment.

## Product limitations (honest claims)

NETRA does not access bank accounts, intercept UPI, block or reverse transfers, guarantee fraud detection or
recovery, verify the legal ownership of accounts, or approve payments automatically.
