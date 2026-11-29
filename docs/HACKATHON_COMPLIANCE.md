# NETRA hackathon compliance audit

Audit date: 2026-11-29. Scope: the whole repository on `main` (uncommitted working tree). Every result below was
produced by a command run during this audit, unless marked otherwise. Nothing was committed, pushed or deployed, and
the official submission system was not touched.

Related: [SUBMISSION_READINESS.md](SUBMISSION_READINESS.md) (repository, deployment, checklists, owner actions) ·
[deploy/cloudrun/README.md](../deploy/cloudrun/README.md) (Cloud Run plan).

## 1. The challenge

| | |
|---|---|
| Title | **Open Innovation: Build Real-World AI Solutions** |
| Challenge | Build a working Generative AI solution, prompt-driven workflow, or vibe-coded prototype that solves a meaningful real-world problem |
| NETRA's impact area | **FinTech & Financial Inclusion**; listed relevant problem: **financial fraud detection** |
| NETRA's users | Indian MSMEs and small businesses (accounts-payable staff, finance approvers, owners) |
| NETRA's problem focus | Supplier impersonation, Business Email Compromise, fraudulent invoices, manipulated payment instructions, beneficiary and bank-detail changes, scam prevention and response |
| Challenge evaluation focus | 1. Real-world impact · 2. Sharp prompting and creativity · 3. Working prototype/demo · 4. Clarity of execution |
| AI evaluation engine criteria | Code quality · Security · Efficiency · Testing · Accessibility · Problem-statement alignment |

**How NETRA fits the "AI solution" wording, stated honestly.** NETRA's runtime AI is **discriminative**: NETRA-BEC
is a fine-tuned XLM-R text classifier, and PaddleOCR is an OCR model. Neither is generative, and this document never
calls them generative AI. NETRA qualifies through the challenge's other two routes: it is a **vibe-coded,
prompt-driven prototype** (built end to end with Claude Code from structured prompts, with `CLAUDE.md`, `AGENTS.md`
and `CONTEXT.md` as the prompt system), and generative AI drafted the synthetic training and calibration examples
(recorded as machine-proposed labels, D-040/D-041). There is **no generative model in the running product**; an LLM
provider remains an open owner decision (OD-01). See §5 (risk R1).

## 2. Six-criterion compliance matrix

| Criterion | Status | Evidence (run in this audit) | Remaining gaps |
|---|---|---|---|
| **A. Code quality** | Meets the bar, with gaps noted | `cargo fmt --check` clean; `cargo clippy --workspace --all-targets -D warnings` clean; `tsc --noEmit` and ESLint clean (web); ruff pyflakes rules (`F`, `E9`) clean on all Python after removing 12 unused imports/f-strings and 2 dead variables; `next build` OK; no `dangerouslySetInnerHTML`, `eval` or `innerHTML` in web/extension | No Python formatter or linter is configured in the project (ruff used ad hoc); 17 `B905` and 3 `B007` style warnings left in offline ML code; `chrono` flagged unmaintained (no fix available); large files (`business_context.rs` 65 KB, `payments.rs` 55 KB) could be split later |
| **B. Security** | Meets the bar for a prototype; production items open | Secret scan 0 hits (408 publishable files + full history, plus every local `.env` secret value checked by exact match); `cargo audit` 0 vulnerabilities; `npm audit` 0 (web, extension, BEC worker); `pip-audit` 0 (doc worker, offline ML lock); RLS/tenant tests pass (`db_security` 10, `vendor_db_security` 3); auth tests 13; new security headers on backend and web (tested); production config fails closed without secrets (verified in the container); logs scanned after E2E: 0 content hits | Repository is **private** (must be public to submit); production KMS (OD-07), MFA, member removal not built; CSP does not restrict scripts (Next.js inline bootstrap); URL analysis/SSRF layer not built (no user-controlled fetching exists today) |
| **C. Efficiency** | Measured; conservative | NETRA-BEC worker: 2.0 s load including SHA-256 of a 1.1 GB model, 2.15 GB RSS, p50 331 ms per message with explanation (M2). In a Linux container: 4 s load, 1.46 GiB, p50 148 ms. OCR: native PDF 39 ms; scanned image 6.9–8.6 s; 1.59 GB RSS. Web JS 797 KiB raw / 254 KiB gzip for all routes. Images: backend 65.6 MB, web 406 MB, BEC worker 393 MB (cut from 1.01 GB by removing foreign ONNX binaries), doc worker 546 MB | Not measured on Cloud Run (no deployment approved); OCR in the x86 image is unverified locally (emulation lacks AVX, §6); web bundle not split per route beyond Next.js defaults |
| **D. Testing** | Strong | Rust **140 passed** (78 unit + 62 integration against real PostgreSQL, incl. tenant isolation); line coverage **82.0%** (cargo-llvm-cov); web Vitest 38; extension 21; ML 52; doc worker 18 (68% statements); BEC worker 11 incl. real-model parity (94.8% lines); browser E2E with real workers: vendor demo **40/40**, evidence **16/16**, accessibility **47/47**; failed-worker paths tested (503, never fabricated output) and checked live | Web/extension coverage not measured (no coverage package installed); no load test; Safari/Firefox untested |
| **E. Accessibility** | WCAG 2.2 AA automated checks pass; manual audit partial | axe-core (WCAG 2.0/2.1/2.2 A+AA + best practice) on **20 page states**: **0 violations, 0 needing review** after fixes; keyboard Tab walk on every page (all controls named, visible focus); keyboard-only login; alert/status announcements; no horizontal scroll at 390 px | No screen-reader session with real users; dark theme not audited (no theme switch exists); no modal dialogs exist to test |
| **F. Problem alignment** | Strong for the core flow | §3 matrix: the core workflow (verified vendor record → message/invoice check → three-person payment-change approval) directly addresses financial fraud for MSMEs and is demonstrated end to end (40/40) | No generative AI at runtime (R1); evidence persistence, payment review and incident response are not built; scope breadth in `ml/` may read as sprawl (R4) |

### Fixes made during this audit

| Area | Change | Test |
|---|---|---|
| Security | Backend sends `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store` | `health::responses_carry_defensive_security_headers` |
| Security | Web sends nosniff, DENY, Referrer-Policy, Permissions-Policy, CSP (`frame-ancestors 'none'; base-uri 'self'; form-action 'self'; object-src 'none'`), HSTS; `X-Powered-By` removed | checked with `curl -I` (dev server and container) |
| Security/deploy | Workers: plain HTTP allowed in production **only on loopback** (D-048) | `config::tests` (public hosts, `127.0.0.1.example`, `ftp://` refused) |
| Model integrity | BEC worker refuses a model that is not the pinned checksum (`NETRA_BEC_EXPECTED_SHA256`) | `pinning.test.mjs`; verified in the container |
| Model integrity | Doc worker stages and SHA-256-verifies pinned OCR models; refuses tampering, missing files, path traversal | `ModelIntegrity` (3 tests); verified in the container (16 files) |
| Reliability | Doc worker graceful shutdown: finishes the in-flight OCR job, then exits 0 (Paddle replaced the SIGTERM handler at the native level; now re-asserted) | `GracefulShutdown` test; manual in-flight test |
| Deploy | Doc image pinned to headless OpenCV (the GUI build crashed on missing `libGL`) | build-time assertion |
| Efficiency | BEC image 1.01 GB → 393 MB | `docker images` |
| Accessibility | `<main>` and `<h1>` on login/register, `<h1>` on approvals and checks, correct heading order on result cards (`CardTitle as=`), darker light-theme destructive colour (contrast), wrapping tab rows (390 px overflow), named tablists, `role=group` on counts, screen-reader status for check completion | `web/e2e/a11y-e2e.mjs` 47/47 |
| Code quality | Python dead code removed (12 unused imports/f-strings, 2 unused variables) | ruff `F` clean; ML 52 pass |
| Clarity | README corrected: modules 2–4 and 6 were marked "Planned" though implemented in part; it claimed LLM extraction that does not exist and "no user interface" | review |

## 3. Problem-statement alignment matrix

Classification: **D** = directly addresses the problem · **S** = supports a core requirement · **O** = optional
supporting feature · **X** = potential distraction for the demo (kept, not deleted).

| Challenge requirement (financial fraud detection for MSMEs) | NETRA feature | Implementation evidence | API / UI workflow | Test evidence | Remaining gap | Class |
|---|---|---|---|---|---|---|
| Detect supplier impersonation and lookalike senders | Business-context rules: exact sender/domain match, lookalike of a verified domain, public-mail domains refused | `risk_engine/business_context.rs`, `vendors/normalise.rs` (`domain_resembles`) | `POST /businesses/{id}/advisory/message`; web Message check → Business context card | unit tests; `vendor_api`; demo step 6 (spoofed domain flagged) | Display-name spoofing only partially covered | **D** |
| Detect manipulated payment instructions and bank-detail changes | Compare stated account/IFSC/UPI (HMAC fingerprints) with the approved method; change phrases in English, Hindi, Hinglish | `risk_engine/observe.rs`, `crypto.rs` | Message check and Upload evidence | unit tests; demo: "payment instructions differ from the approved method" | Amount anomaly needs ≥ 5 recorded payments | **D** |
| Fraudulent invoices | Local document pipeline: native PDF text, PaddleOCR for scans, QR detection (never opened), field candidates with provenance; invoice compared with the vendor record | `ml/doc`, `modules/extraction.rs` | `POST /businesses/{id}/advisory/evidence`; web Upload evidence | doc worker 18; evidence E2E 16/16 | OCR account numbers always need manual confirmation; evidence not stored yet | **D** |
| Prevent loss: verify before trusting new bank details | Encrypted, versioned payment methods; **three-person** change approval with call-back to a previously verified contact and read-back; old method stays active | migration `20261129000003`, `vendors/payments.rs` (D-045, D-046) | Vendor page → Payment changes; Change approvals inbox | `vendor_api` 8, `vendor_db_security` 3; demo steps 8–11 (self-approval refused) | A two-person business cannot complete the rule (no approval policies yet) | **D** |
| AI that understands the communication | NETRA-BEC 0.3.2 (own fine-tuned XLM-R, ONNX, local): intent, manipulation indicators, generic phishing signal, sentence-level explanation | `ml/netra-bec-worker`, D-042, D-044 | Message check → Model prediction (advisory) | worker 11 incl. real-model parity; `model_advisory` 2 | Registry status Evaluated, not Adopted: advisory only by design; synthetic training data | **S** |
| Explainable, honest results | Outcomes `requires_verification` / `no_discrepancy_found` / `insufficient_context`; each finding names its source; no fraud probability; model excluded from the outcome | D-047 | result cards | tests assert `model_signals_used_in_outcome: false` | — | **S** |
| Trustworthy for real businesses | Auth (Argon2id, sessions, CSRF), RBAC, PostgreSQL RLS, audit logs, encryption | Day 2 + Day 3 | all routes | auth 13, business 7, db_security 10 | MFA, KMS (production) | **S** |
| Usable by non-technical finance staff | Web app: vendor directory, vendor detail (8 tabs), approval inbox, checks | `web/src` | — | Vitest 38; a11y 47/47 | Hindi UI not built | **S** |
| Respond after an attack | Rapid Incident Response; post-payment recovery coordination | not built | — | — | Whole module | **O** (planned) |
| Cross-case intelligence | Scam Intelligence Graph | not built | — | — | Whole module | **X** for this submission |
| Analyse from the inbox | Browser extension | skeleton (health only) | — | extension 21 | No check flow yet | **X** for the demo |
| Bulk / scripted use | CLI | `netra health` only | — | CLI 9 | No authentication (P-016) | **X** for the demo |
| Research tooling | Laya shadow evaluation, NETRA-Vision LoRA, annotation calibration, gold-dataset tooling | `ml/` | — | ML 52 | Not part of the product flow | **X** for the demo (keep as supporting evidence of ML rigour) |

### Challenge evaluation focus

| Focus | How NETRA addresses it | Evidence | Gap |
|---|---|---|---|
| Real-world impact | A concrete, costly MSME problem (supplier bank-change fraud) solved with the business's own verified records, not generic filtering | demo flow §N of SUBMISSION_READINESS; PROJECT_CHARTER | Synthetic data only; no pilot users |
| Sharp prompting and creativity | Prompt-driven build with a persistent prompt system (`CLAUDE.md`, `AGENTS.md`, `CONTEXT.md`, decision log); generative AI used to draft synthetic data under strict labelling rules; creative core idea: verify against business context rather than detect "spam" | repository docs, `docs/DECISIONS.md` | No runtime generative feature (R1) |
| Working prototype/demo | Real browser demo with real model and OCR workers | vendor demo 40/40, evidence 16/16 | Not yet on a public Cloud Run URL |
| Clarity of execution | Explicit statuses, decision log, honest limitations, consistent UI wording ("advisory", "not a bank confirmation") | README, CONTEXT, this document | README previously overstated/understated status (fixed) |

## 4. Security audit summary

| Area | Finding | Status |
|---|---|---|
| Secrets | 0 hits in 408 publishable files and in the full history (1 commit: the GitHub-generated README). `.env` is git-ignored; `.env.example` holds only `replace-with-*` placeholders and empty keys. The development encryption keys were preserved | Verified (`scripts/compliance/submission_check.py`) |
| Passwords and sessions | Argon2id; server-side sessions with rotation, expiry and idle timeout; `__Host-` secure cookie in production; CSRF token plus Origin allow-list; login/registration rate limits (observed live: registration returned 429 after repeated E2E sign-ups) | Verified by tests (Day 2) |
| Tenant isolation | Membership + role checked before any business query; FORCE RLS on all tenant tables; runtime role unprivileged; cross-tenant tests | Verified (`db_security`, `vendor_db_security`) |
| Payment data | AES-256-GCM with per-record AAD and random nonces; HMAC-SHA-256 fingerprints with a separate key; masked values only in API responses; demo pages checked for unmasked numbers | Verified (D-045, demo checks) |
| Uploads | Signature-based type detection, 15 MB / 20 pages / 90 s limits, one OCR job at a time; QR payloads never opened | Verified (doc worker tests) |
| SSRF | The backend only calls the two configured worker URLs, validated as loopback/private; no user-supplied URL is fetched (URL analysis is not built) | Verified by code review |
| SQL injection / path traversal | SQLx bound parameters; the few dynamic SQL strings use constants/enum table names (`AssertSqlSafe`, reviewed); uploads are processed in memory, never written by user-supplied name; model checksum entries reject `..`/absolute paths | Verified by review and tests |
| Logs | E2E service logs (backend, both workers, web): 0 hits for fixture account numbers or message text | Verified |
| Headers | Added in this audit (§2) | Verified |
| Dependencies | cargo audit 0 vulns (1 unmaintained warning: `chrono`), npm audit 0 ×3, pip-audit 0 ×2 | Verified |
| Not claimed | No penetration test; production KMS, MFA and WAF not in place | Open |

## 5. Remaining risks

| # | Risk | Impact | Recommendation |
|---|---|---|---|
| R1 | The challenge headline says "Generative AI"; NETRA's runtime AI is discriminative | Evaluators may weigh this | Present NETRA as a vibe-coded, prompt-driven prototype with its own trained model. Optionally (owner decision, OD-01) add **one** narrowly scoped generative step, for example drafting the vendor call-back verification script from structured findings, with no authority over outcomes. Do not add models just to impress |
| R2 | Repository is private | Submission ineligible | Owner makes it public after reviewing §F of SUBMISSION_READINESS |
| R3 | No Cloud Run deployment; OCR in the x86 image unverified (local emulation lacks AVX) | No valid submission URL yet | Owner approves project/region/cost; deploy and run the first-deployment checks |
| R4 | `ml/` research tooling is large relative to the product flow | "Unnecessary features" perception | Keep it; README and demo lead with the core fraud workflow |
| R5 | Synthetic data only; model not Adopted | Real-world accuracy unknown | State it plainly in the demo; it is an honest strength, not a hidden weakness |
