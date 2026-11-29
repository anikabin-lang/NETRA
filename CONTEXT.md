# CONTEXT.md — NETRA Project State

> **Last updated:** 2026-11-29 (Hackathon compliance audit: six criteria, submission restrictions, Cloud Run preparation, accessibility fixes; NOT READY to submit until the owner commits/pushes, makes the repo public and deploys to Cloud Run)
> **Read this first in every session.** It is a concise snapshot of the *actual* project state. It links to
> other documents rather than repeating them. Never record planned work as done.

## Mandatory update rule

After every meaningful development task, architectural decision, feature implementation, bug fix, database
change or dependency change, **update this file before finishing the task**. Record: what changed, why, files
created/modified, decisions made, tests run with **actual** results, what remains incomplete, and the next step.
Keep it current and concise. Replace stale content; keep only the last ~10 entries in "Recent significant changes"
(older history lives in Git and CHANGELOG.md).

Status vocabulary: **Proposed · Approved · In Progress · Implemented · Verified · Deferred**.

---

## 1. Project identity

**NETRA**: *Multimodal AI-Powered Financial Scam Prevention & Rapid Response Platform*. A B2B platform that protects
Indian MSMEs from supplier impersonation, fraudulent invoices, BEC, suspicious payment instructions and payment
diversion. → [docs/PROJECT_CHARTER.md](docs/PROJECT_CHARTER.md)

**Users / roles:** `owner`, `admin`, `finance_operator`, `approver_auditor`. **Modules:** (1) Vendor Intelligence,
(2) Evidence Intake, (3) AI Extraction, (4) Risk Engine, (5) Scam Intelligence Graph, (6) Payment Verification,
(7) Incident Response. → [docs/PRODUCT_REQUIREMENTS.md](docs/PRODUCT_REQUIREMENTS.md)

**Deadline:** hackathon prototype in about 6–7 days from 2026-11-28 (D-017). All three interfaces stay in scope.
**Challenge:** "Open Innovation: Build Real-World AI Solutions", impact area **FinTech & Financial Inclusion**
(financial fraud detection). Rules: max **2** submission attempts (latest counts; owner-only), **public** repo, **one**
branch, repo **< 10 MB**, app on an official **Cloud Run** URL. Runtime AI is discriminative (classifier + OCR); never
call it generative. → [docs/HACKATHON_COMPLIANCE.md](docs/HACKATHON_COMPLIANCE.md), [docs/SUBMISSION_READINESS.md](docs/SUBMISSION_READINESS.md)
→ [Hackathon schedule](docs/DEVELOPMENT_ROADMAP.md#hackathon-schedule-proposed-2026-11-28)

## 2. Architecture and stack

- Rust 1.100.1 modular monolith: `netra-server` (Axum 0.8, Tokio, SQLx 0.9, Tracing, argon2 0.6, sha2, getrandom) plus `netra-cli` (Clap, reqwest). → [SYSTEM_ARCHITECTURE.md](docs/SYSTEM_ARCHITECTURE.md)
- PostgreSQL 18.7 (Compose, host port 5433). **Two roles:** `netra_migrator` (owns the schema, runs migrations) and `netra_app` (restricted runtime). RLS is ENABLED and FORCED on tenant tables. → [DATABASE_SCHEMA.md §2](docs/DATABASE_SCHEMA.md#2-database-roles-and-row-level-security)
- Web: Next.js 16.4.6 + shadcn/ui; the browser reaches the API through the same-origin `/netra-api` rewrite. Extension: MV3. CLI: health only.
- AI (D-029): the platform stays multimodal through its pipeline (parsers, OCR, replaceable LLM provider, OD-01). **Track A, NETRA-BEC** (XLM-R Base text classifier) has been **trained and evaluated** locally but is **not integrated and not production-ready**. **Track B, NETRA-Vision** (LoRA on Qwen3.5-2B-4bit via MLX-VLM) completed a feasibility run. Offline work lives in `ml/` (isolated uv environments). → [AI_ML_DESIGN.md §7](docs/AI_ML_DESIGN.md#7-own-models-two-track-strategy-d-029-supersedes-the-model-details-of-d-027)

## 3. Current development stage

- Phase 0 (docs): Implemented. Phase 1 (foundation): Verified.
- **Phase 2 (identity, tenancy, RBAC, audit): Implemented and tested 2026-11-28.** Email verification and TOTP MFA are *Deferred*.
- **Phase 3 (vendor intelligence): Implemented and tested 2026-11-29 (Day 3).** Approval policies (VI-09) and CSV import (VI-12) not built.
- Phase 4 (evidence storage + extraction pipeline persistence) is next.

## 4. Decisions

[docs/DECISIONS.md](docs/DECISIONS.md): D-001 to D-028 approved (Day 2 added D-024 role separation, D-025 tenant
isolation, D-026 sessions/CSRF, D-027 NETRA-BEC, D-028 test DB). Proposals P-012 to P-016 cover: owner not invitable,
member list for owner/admin, own platform audit events, registration reveals duplicate emails, extension/CLI token
design. ML (2026-11-29): D-036–D-040 approved; P-017 taxonomy v2 and P-018 model candidates proposed; OD-23 (annotators) and OD-24 (real/public data policy) open. Day 3 (2026-11-29): **D-045** payment-identifier encryption (AES-256-GCM + per-business HMAC; OD-07 resolved for dev only), **D-046** maker-checker (requester ≠ verifier ≠ approver, trusted-channel + read-back verification), **D-047** deterministic business-context rules (model excluded from the outcome). **Open and urgent:** OD-01 (LLM provider plus consent), needed for Day 4. Also open: OD-02 (storage) and
OD-03 (jobs), both Day 4; OD-19 (NETRA-BEC labelling); OD-20 (shared rate limiter).

## 5. Feature status

| Area | Status | Notes |
|---|---|---|
| Health endpoints, config, logging, graceful shutdown | Verified (Day 1) | |
| DB role separation; server refuses privileged runtime role; `netra-server migrate` | **Verified** | `scripts/db/provision.sh`; refusal confirmed by a manual run as superuser |
| Migration `20261128000002_identity_tenancy` (6 tables, RLS, grants) | **Verified** | Applied to `netra` and `netra_test` by `netra_migrator` |
| Register / login / logout / me; sessions, rotation, expiry, idle timeout | **Verified** | API tests + browser E2E |
| CSRF token + Origin allow-list; login/registration rate limits | **Verified** | API tests; curl through the Next.js proxy |
| Businesses: create, list, get; members; invitations + acceptance; business audit log | **Verified** | API tests + browser E2E |
| RBAC matrix (`modules/auth/rbac.rs`) + `businesses::authorize` gate | **Verified** | Unit matrix test; per-role HTTP tests |
| Audit logging (append-only, sensitive keys stripped) | **Verified** | Tests |
| Web: /login, /register, protected `(app)` layout, workspaces, join by code, workspace page, invite, sign-out | **Verified** | Vitest (26) + browser E2E (18 checks, installed Chrome) |
| Email verification, password reset, TOTP MFA | **Deferred** | No email infrastructure; MFA moved later |
| Member removal and role change, `security_events`, account lockout state | Not started | |
| Extension/CLI authentication | Designed only (P-016) | Clients unchanged; they call only public health endpoints |
| NETRA-BEC (Track A) | **Trained + Evaluated** (synthetic); **not Validated**; not integrated | v0.1 blind macro-F1 **0.760** (97% legitimate false alarms) vs TF-IDF **0.850** (60%). v0.2's 0.875 is not blind and not used for comparison. ONNX verified (v0.1, v0.2) |
| Laya (`@receptron/laya` 0.2.0) | **Evaluated; not adopted; shadow worker implemented** (D-032, D-037) | Zero-shot macro-F1 0.527 (en) / 0.338 (multilingual). Worker: 2.3 GB RSS, about 7 s/request, 6 tests. Backend flag off by default; HTTP client deferred |
| NETRA-BEC task reformulation | **Approved** (D-036) | Intent (multiclass) + indicators (multi-label); fraud decided by Rust context checks |
| NFMD Gold v1 | **Process + tooling ready; no gold labels** (D-038) | 318 Claude drafts (unreviewed); blind test not written; needs human annotators (OD-23) |
| NETRA-BEC 0.3.2 (own trained model) | **Trained + Evaluated; advisory only; not adopted** (D-044) | Served by `ml/netra-bec-worker`; `POST /businesses/{id}/advisory/message`. Phishing head = generic spam/phishing (MeAJOR), not BEC |
| Document intelligence (`ml/doc`) | **Implemented (advisory)** (D-043) | PDF/OCR/QR/field candidates; `POST /businesses/{id}/advisory/evidence`; web "Upload evidence". Tesseract not installed (would need system-wide brew) |
| Human annotation calibration (`ml/calibration/`) | **Ready to distribute; 0 submissions; participants not registered** | 30-draft batch `calib-01`, two packets (opaque IDs, no proposals), strict import, gated adjudication, audit log, quality report. Real-Chrome E2E 35/35. Taxonomy issues T1–T11 in `TAXONOMY_APPROVAL.md` (P-017 pending). Drafts insufficient for training even after annotation (`ml/TRAINING_READINESS.md`) |
| ML foundation: taxonomy v2, tiers, group split, metrics, annotation I/O | **Implemented (tooling); taxonomy Proposed** (D-040, P-017) | `ml/ML_AUDIT.md`. v2 drafts carry *proposed* labels only. Multi-task training code smoke-tested only (P-018). Public data blocked pending OD-24 |
| `risk_engine::contracts` | **Implemented (types)** (D-039) | Model registry; only `Adopted` models can produce signals (none) |
| `risk_engine::classifier` (Rust model-signal contract) | **Implemented** (interface only) | 4 unit tests; signals capped at Medium |
| NETRA-Vision (Track B) | **Trained + Evaluated**; **not adopted for account extraction** (D-033) | 60 held-out images: all fields 28%→77% (p<0.001); bank-change 68%→82%; account digits 100%→92%. Field reliability: `ml/reports/netra-vision-v0.1/field_reliability.json` |
| Vendor Intelligence (migration `20261129000003`; `modules/vendors`; `crate::crypto`) | **Verified** (Day 3) | Vendors, contacts, domains, encrypted versioned payment methods, change requests (3 people), payment history, activity. `vendor_api` 8 + `vendor_db_security` 3 + unit tests; live demo 40/40 |
| Business-context rules (`risk_engine::observe`, `business_context`) | **Verified** (Day 3, deterministic, advisory) | Both advisory endpoints return `business_context: evaluated` and `risk_assessment: rules_only`. Model excluded from the outcome |
| Web Vendor Intelligence | **Verified** (Day 3) | `/vendors`, `/vendors/{id}` (8 tabs), `/approvals`, Business context in Message check; Vitest 38; live browser demo |
| CLI vendor commands | **Not built** | CLI has no authentication yet (P-016); building it needs the token design first |
| Evidence storage, payments, graph, incidents | Not started | |

## 6. Blockers and warnings

1. `~/.cargo/bin` is not on the shell PATH: run `. "$HOME/.cargo/env"` first.
2. Port 5432 belongs to another project (`back2u-postgres`); NETRA uses **5433**. Do not touch the other container.
3. **After pulling these changes, `.env` needs the new variables** (see `.env.example`), followed by `scripts/db/provision.sh`. Otherwise the server refuses to start.
4. OD-01 (LLM provider) is still undecided and is needed by Day 4.
5. The extension's new error messages are still unchecked in real Chrome (reload it on `chrome://extensions`).
6. **Payment endpoints need `NETRA_FIELD_ENCRYPTION_KEYS` and `NETRA_FINGERPRINT_KEY`** (see `.env.example`). Development keys were appended to the local `.env` on 2026-11-29. Data encrypted with them is unreadable if they are lost. They are required in production (KMS).
7. Hardware is a base **Apple M2** (not M2 Pro) with 16 GB. NETRA-BEC training reserves about 8 GB of MPS memory and swap was already about 3.3 GB in use, so never run two heavy ML jobs, or ML training during app demos.

## 7. Known limitations (security and otherwise)

- Email is not verified; registration reveals duplicate emails (P-015). No MFA. No breached-password check.
- Rate limits are in-memory and per process, and keyed by client IP. Behind the Next.js proxy all browsers share one IP (OD-20).
- No CORS layer, no security headers (CSP/HSTS), no session clean-up job. `security_events` table not created.
- `users` and `auth_sessions` are intentionally not under RLS (global identity tables, protected by grants plus code).
- Invitation codes are shown in the UI and API **only in development** (no email delivery).
- The 408 timeout path is still untested. The browser E2E script lives in the session scratchpad, not the repo (adopting Playwright is proposed).
- Development DB contains synthetic `e2e-*`/`proxy-check-*` test accounts from verification runs.

## 8. Important file locations

| Path | Purpose |
|---|---|
| `deploy/postgres/provision-{roles,database}.sql`, `scripts/db/provision.sh` | Role/grant provisioning (run as container superuser) |
| `migrations/20261128000002_identity_tenancy.sql` | Identity tables, RLS policies, grants |
| `crates/netra-server/src/{tenancy,extract,db,config,error}.rs` | RLS context helpers, extractors, role check, config |
| `crates/netra-server/src/modules/auth/` | `password`, `token`, `session` (extractor, cookie, CSRF), `rbac`, `rate_limit`, `validation`, `routes` |
| `crates/netra-server/src/modules/businesses/` | `access::authorize` (the gate), `service`, `routes` |
| `crates/netra-server/src/modules/audit/mod.rs` | `audit::record` |
| `crates/netra-server/tests/{common/mod.rs,auth_api,business_api,db_security,health}.rs` | Integration and security tests (`netra_test`) |
| `migrations/20261129000003_vendor_intelligence.sql`, `crates/netra-server/src/crypto.rs`, `src/modules/vendors/{mod,normalise,routes,payments,history,facts}.rs`, `src/modules/risk_engine/{observe,business_context}.rs` | Vendor Intelligence, encryption, business-context rules |
| `crates/netra-server/tests/{vendor_api,vendor_db_security}.rs`, `web/e2e/vendor-demo-e2e.mjs` | Vendor tests and the Day 3 demo (test fixtures, test DB) |
| `web/src/lib/api/vendors.ts`, `web/src/components/vendors/*`, `web/src/app/(app)/businesses/[businessId]/{vendors,approvals}/` | Vendor UI |
| `web/src/proxy.ts`, `web/src/lib/{api/identity.ts,api/types.ts,auth/}` | Route protection, API calls, validation |
| `web/src/app/(auth)/`, `web/src/app/(app)/`, `web/src/components/{session-provider,app-shell}.tsx`, `web/src/components/workspace/` | Auth pages and signed-in app |

## 9. Git state

- Branch `main` only, tracking `origin/main` at `3baa452`. **All work since then is uncommitted. No commits, no pushes, no other branches.**
- GitHub repository is **private** (verified 2026-11-29); the owner must make it public before submission.

## 10. Latest testing status (actual results)

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 (after one `cargo fmt` pass, formatting only) |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo test --workspace -- --include-ignored` (Compose DB, `netra_test`) | **81 passed, 0 failed**: server unit 35, auth API 13, business API 7, DB security 10, health 7, CLI 9 |
| `cargo test --workspace` (no DB) | 49 passed, 32 skipped as DB-only |
| Web typecheck / lint / test / build | exit 0 / exit 0 / **26 passed** / exit 0 |
| Extension typecheck / test / build | exit 0 / **21 passed** / exit 0 (unchanged today) |
| Manual: server as superuser | refused to start (superuser, BYPASSRLS, CREATEROLE) |
| Manual: `netra-server migrate`; unknown subcommand | exit 0; exit 2 with a message |
| Manual: dev DB after startup | tables owned by `netra_migrator`, RLS forced on 4 tenant tables, app connects as `netra_app` |
| Manual: curl via `/netra-api` | Set-Cookie on login, cleared cookie on logout, foreign Origin 403, missing CSRF 403, 401 after logout, `/` redirects without cookie |
| Browser E2E (installed Chrome, headless, puppeteer-core script in scratchpad) | **18/18 checks passed**: redirects, validation, register, HttpOnly cookie, no web storage, invite, sign-out, wrong password, login, join by code, finance-operator restriction, outsider 404, member list |
| Docs | 156 relative links OK after fixing one stale anchor; 13 Mermaid diagrams parse |
| ML: NETRA-BEC v0.1 (blind) / v0.2 (not blind) | macro-F1 0.760 / 0.875; TF-IDF 0.850 / 0.955; untrained head 0.048; legitimate false positives 97% / 42% (`ml/reports/netra-bec-v0.*/evaluation.md`) |
| ML: ONNX export (v0.2) | passed: dynamo, opset 20; logit diff 2.5e-5; argmax 100%; `tokenizer.json` parity 0/360 mismatches; CPU p50 26 ms |
| ML: NETRA-Vision | base vs LoRA on 12 images: all fields 66.7% → 75.0%; adapter added one account-digit error |
| Rust after ML changes | `cargo clippy -p netra-server --all-targets -D warnings` exit 0; classifier tests 4/4 |
| Model comparison (same 360 records; synthetic labels) | TF-IDF 0.850 / NETRA-BEC v0.1 0.760 / Laya EN 0.527 / Laya multilingual 0.338 macro-F1. Legitimate false-alarm rates 60% / 97% / 40% / 38%. `ml/reports/model-comparison-v0.1/` |
| ML foundation (2026-11-29) | `unittest discover`: **38 passed**. `audit/verify_results.py`: **8/8 MATCH**, dataset hashes match. Leakage audit v0.1/v0.2: 0 crossing. Smoke runs (XLM-R / IndicBERT v2 tokenizers, tiny random encoder): finite losses, NOT EVIDENCE. Rust `taxonomy_v2_matches_ml_vocabulary` passes. Same session: `cargo fmt --check` exit 0, `cargo clippy --workspace --all-targets --all-features -D warnings` exit 0, `cargo test --workspace -- --include-ignored` **92 passed** (server unit 46, auth API 13, business API 7, DB security 10, health 7, CLI 9); Laya worker 6/6; docs 187 links OK, 14 Mermaid diagrams parse |
| **Compliance audit (2026-11-29)** | `cargo test --workspace -- --include-ignored` **140 passed, 0 failed** (unit 78, auth 13, business 7, db_security 10, evidence 2, health 8, model 2, vendor_api 8, vendor_db_security 3, CLI 9); fmt + clippy clean; **Rust line coverage 82.04%** (cargo-llvm-cov). Web Vitest 38, tsc/eslint/build clean. Extension 21. ML 52 (ruff `F` clean). Doc worker **18** (68% stmt). BEC worker **11** with real model (94.8% lines). Real-worker browser E2E: vendor demo **40/40**, evidence **16/16**, **accessibility 47/47** (axe: 0 violations on 20 page states). Logs 0 content hits. cargo audit 0 vulns (chrono unmaintained), npm audit 0 ×3, pip-audit 0 ×2. Secret/size gate PASS (408 files, 5.61 MiB raw, 1.05 MiB packed). Docker: backend 65.6 MB, web 406 MB, BEC 393 MB (arm64), doc 546 MB (amd64; OCR unverified under emulation, no AVX) |
| **Day 3 Vendor Intelligence (2026-11-29)** | `cargo test --workspace -- --include-ignored` **139 passed, 0 failed** (server unit 78, auth 13, business 7, db_security 10, evidence 2, health 7, model 2, vendor_api 8, vendor_db_security 3, CLI 9). fmt + clippy `-D warnings` clean. Migration fresh-apply (rolled back) + dev/test upgrade OK. Web Vitest **38**, tsc/eslint/build clean. Live demo with real workers on the **test DB**: **40/40**; evidence E2E regression 16/16; logs 0 content hits. Extension 21, ML 52, doc worker 14, BEC worker 10 pass. Docs 221 links / 19 Mermaid OK |
| NETRA-BEC 0.3.2 + document intelligence (2026-11-29) | ML unittest **52 passed**. Doc worker **14 passed**. NETRA-BEC worker **10 passed** (real-model parity: 0 tokenizer mismatches, logit diff 0). `cargo test --workspace -- --include-ignored` **103 passed**. fmt and clippy clean. Web Vitest **30 passed**; tsc and eslint clean; production build OK. Live browser E2E (real workers) **16/16**. Logs: 0 content hits |
| ML calibration sprint (2026-11-29) | `unittest discover`: **43 passed**. Real-Chrome E2E (`ml/tests/browser/annotator_e2e.mjs`, scratchpad puppeteer-core, temp batch, test labels only): **35/35** after fixing a lost-click bug in the navigator. Same session: `verify_results.py` 8/8 MATCH; `cargo fmt --check` ok; clippy `-D warnings` ok; `cargo test --workspace -- --include-ignored` **92 passed, 0 failed**; Laya worker 6/6; docs 210 links / 52 files OK; 14 Mermaid diagrams parse |
| Not tested | Annotator page in Safari/Firefox; CSV filled in a spreadsheet app; real reviewers. MFA (not built), 408 timeout, the extension in Chrome after the Day 1 fix |

## 11. Exact next task: owner submission actions, then Day 4, Phase 4 (evidence storage and case records)

**First (owner, from docs/SUBMISSION_READINESS.md §M):** authorise commit + push to `main`; make the repo public; approve
a Google Cloud project/region/budget and run `deploy/cloudrun/README.md` §4–§5 (verify OCR on real x86); decide
risk R1 (optional narrowly scoped generative step, OD-01). Re-run `python3 scripts/compliance/submission_check.py` and
the E2E suites (`vendor-demo-e2e.mjs`, `evidence-e2e.mjs` with `FIXTURES=../ml/doc/fixtures/generated`, `a11y-e2e.mjs`).
Day 4 feature work stays on hold until these are done or the owner says otherwise.


**Run the stack** (all loopback; tokens freshly generated or in the scratchpad):
1. `cd ml/netra-bec-worker && NETRA_BEC_WORKER_TOKEN=… NETRA_BEC_MODEL_DIR=../artifacts/netra-bec-0.3.2 node main.mjs`
2. `cd ml/doc && NETRA_DOC_WORKER_TOKEN=… PYTHONPATH=. .venv/bin/python -m netra_doc.server`
3. Start the backend with the `NETRA_BEC_WORKER_*` and `NETRA_DOC_WORKER_*` variables. Payment endpoints need the field
   encryption keys (in `.env`).
4. Demo / E2E: run the backend with `DATABASE_URL=$NETRA_TEST_DATABASE_URL`, then
   `NETRA_PUPPETEER_CORE=… node web/e2e/vendor-demo-e2e.mjs`.

Check free memory first. Never train while the workers are loaded.

**Day 4 scope (proposed):**
1. Persist evidence: `evidence_files` with SHA-256 and private storage (OD-02), `extractions` and `extracted_entities` with
   provenance. Link change requests to stored evidence by ID, not just a hash.
2. Store each advisory run as a `risk_assessment` record with its business-context findings, so findings survive the request.
3. Payment review (Module 6): record a payment instruction, run the business-context rules, and approve with maker-checker,
   reusing D-046.
4. Optional: approval policies (VI-09, e.g. let a two-person business configure its rules), and a "confirm full account number"
   step for OCR-sourced numbers.

Still needs **people**: OD-23 reviewers, P-017 taxonomy approval, OD-01 LLM provider, OD-02 storage, and the production KMS (OD-07).

## 12. Recent significant changes

| Date | Change | Key files | Verification |
|---|---|---|---|
| 2026-11-29 | **Hackathon compliance audit (no new product features).**<br>- Audit of all six criteria and submission rules; exact challenge statement recorded; alignment matrix.<br>- Status: NOT READY to submit (private repo, nothing pushed, no Cloud Run URL), all owner actions.<br>- Security: secret scan 0 hits in files + history; dependency audits clean; new security headers on backend and web.<br>- Cloud Run prepared (D-048, Proposed): 4 Dockerfiles, sidecar `service.yaml`, migration job, pinned model manifest + OCR checksums; worker loopback HTTP allowed in production.<br>- Model pinning (BEC) and OCR model verification (doc); doc worker graceful shutdown fixed (Paddle overrode SIGTERM); doc image OpenCV fix; BEC image 1.01 GB → 393 MB.<br>- Accessibility: axe on 20 page states, 0 violations after fixes (main/h1, contrast, heading order, reflow, status announcements).<br>- README corrected (stale statuses, false LLM claim); Python dead code removed.<br>- `scripts/compliance/submission_check.py` size/secret/branch gate. | `docs/{HACKATHON_COMPLIANCE,SUBMISSION_READINESS}.md`, `deploy/cloudrun/**`, `.dockerignore`, `scripts/compliance/submission_check.py`, `src/{app.rs,config.rs}`, `tests/health.rs`, `ml/netra-bec-worker/{model,main}.mjs`, `test/pinning.test.mjs`, `ml/doc/netra_doc/{server,models_check}.py`, `ml/doc/tests/*`, `web/next.config.ts`, `web/e2e/a11y-e2e.mjs`, web a11y fixes, `README.md`, `.gitignore`, DECISIONS D-048 | §10 |
| 2026-11-29 | **Day 3: Vendor Intelligence Engine (D-045 to D-047).**<br>- Migration with 7 RLS-forced tables, composite tenant foreign keys, immutability triggers and column grants.<br>- AES-256-GCM + per-business HMAC (UPI IDs too); development keys come from the environment.<br>- Vendors, contacts, domains (IDN, lookalike detection, public-mail refusal); payment history with corrections and duplicate invoices.<br>- Every payment method goes through a change request: requester ≠ verifier ≠ approver, a trusted contact verified before the request, read-back comparison, atomic approval, 14-day expiry.<br>- Business-context rules on both advisory endpoints (model excluded from the outcome).<br>- Web: dashboard, directory, vendor detail, approval inbox, Business context section.<br>- Fixed during testing: version reuse after a rejection, lookalike sender not identifying the vendor, requester check ordering.<br>- The CLI was left unchanged because it has no authentication. | `migrations/20261129000003_*`, `src/crypto.rs`, `src/modules/vendors/**`, `src/modules/risk_engine/{observe,business_context,advisory,routes}.rs`, `config.rs`, `state.rs`, `app.rs`, `tests/vendor_*.rs`, `tests/{model,evidence}_advisory.rs` (placeholder assertions updated), `web/src/{lib/api/vendors*,components/vendors/**,app/(app)/businesses/[businessId]/{vendors,approvals}}`, `message-check.tsx`, `app-shell.tsx`, `web/e2e/*`, `.env.example`, docs | §10 |
| 2026-11-29 | **NETRA-BEC 0.3.2 and document intelligence (D-041 to D-044).**<br>- Recovered the interrupted checkpoint (sha `5760b8b2…`, read-only).<br>- Memory-safe trainer, one process at a time: peak MPS 6.5 GB, previously ~12 GB.<br>- r2 continuation + r3 head retraining; comparison with separate XLM-R / IndicBERT models.<br>- Single TREC-07 evaluation: AUPRC 0.989, false alarms 0.89%, missed 19.2%; TF-IDF 0.974 / 2.2% / 23%.<br>- Intent macro-F1 0.60 and indicators 0.35 on unseen synthetic families.<br>- Exported bundle `ml/artifacts/netra-bec-0.3.2` (ONNX sha `0e0517b6…`); worker parity exact.<br>- `ml/doc` worker: native PDF text, PaddleOCR en + Devanagari, QR, field candidates, EML.<br>- Evidence endpoint + web upload; live E2E 16/16 with no content in logs.<br>- PaddleOCR-VL-1.6 works on the M2 but is not integrated; DINOv2 is unsuitable for same-template documents | `ml/netra_bec/v3/**`, `ml/doc/**`, `ml/netra-bec-worker/**`, `ml/vision/dinov2_similarity.py`, `crates/netra-server/src/modules/{extraction.rs,risk_engine/**}`, `config.rs`, `state.rs`, `lib.rs`, `tests/{model_advisory,evidence_advisory}.rs`, `web/src/{lib/api/advisory*,components/workspace/message-check.tsx}`, `web/e2e/evidence-e2e.mjs`, docs | §10 |
| 2026-11-29 | **ML calibration sprint (preparation).**<br>- Taxonomy review: T1–T11, no changes; P-017 pending.<br>- 30-record batch `calib-01` and isolated reviewer packets.<br>- `netra_gold.calibration`: strict import, gated adjudication, audit log, quality report.<br>- Annotator page: packet mode, unclear flag, missing-field checks, lost-click fix.<br>- Schema accepts `REVIEWER_01`-style IDs; adjudicator ≠ reviewer.<br>- Gap analysis, authoring worklist, training-readiness checklist.<br>- No annotations simulated; no training | `ml/calibration/**`, `ml/netra_gold/{calibration,gaps,build_annotator,schema_v2,annotation_io}.py`, `annotator_template.html`, `ml/tests/{test_calibration.py,browser/annotator_e2e.mjs}`, `ml/{HUMAN_AUTHORING_WORKLIST,TRAINING_READINESS}.md`, docs | §10 |
| 2026-11-29 | **ML foundation.** Audit (all results re-verified; synthetic test too small to rank models; no cross-split leakage; v1 indicator context leak), taxonomy v2, schema v2 with provenance/tiers/groups, context checks, migration to v2 drafts, dedup, group split + leakage audit, metrics, perturbations, annotation CSV/JSONL + offline page, multi-task training code (smoke only), IndicBERT v2 + public-data licence checks | `ml/{ML_AUDIT,NETRA_ML_TAXONOMY,GOLD_DATASET_PLAN,EXPERIMENT_PLAN}.md`, `ml/netra_gold/{taxonomy_v2.json,schema_v2,context_checks,migrate_v2,dedup,split,metrics,perturb,annotation_io,build_annotator}.py`, `ml/netra_bec/multitask.py`, `ml/audit/`, `ml/configs/*v2*`, `ml/tests/test_gold_v2.py`, `contracts.rs`, docs | §10 |
| 2026-11-29 | **ML evaluation foundation.** Task reformulated (D-036); NFMD Gold process, tooling, 318 drafts, pre-registered blind protocol (D-038); Laya shadow worker + backend flag + typed contracts (D-037, D-039); results reproduced; linear sweep; vision field reliability; vision figure corrected | `ml/gold/**`, `ml/netra_gold/**`, `ml/tests/`, `ml/laya-eval/worker/**`, `crates/netra-server/src/{config.rs,modules/risk_engine/contracts.rs}`, `.env.example`, AGENTS.md rules 17–18, docs | §10 + AI_ML_DESIGN §9 |
| 2026-11-28 | **Model validation round.** Laya evaluated (Node 26 OK; multilingual unsupported by the package; not adopted); consolidated comparison on the identical split; NETRA-Vision 60-image paired benchmark (adapter hurts account digits); manual label check (2/12 context-dependent) | `ml/laya-eval/**`, `ml/netra_bec/benchmark.py`, `ml/vision/compare_vision.py`, `ml/reports/{model-comparison-v0.1,laya-eval-v0.1,netra-vision-v0.1}`; docs: AI_ML_DESIGN §8, DECISIONS D-032–D-035, ARCHITECTURE, TESTING, ROADMAP | AI_ML_DESIGN §8 |
| 2026-11-28 | **AI model strategy (D-029–D-031).** `ml/` environments; synthetic dataset v0.1/v0.2 with scenario splits; NETRA-BEC trained on MPS, evaluated against baselines, ONNX verified; Rust `TextClassifier` contract; NETRA-Vision LoRA feasibility on Qwen3.5-2B | `ml/**` (code, configs, reports; data, artifacts and cache git-ignored), `crates/netra-server/src/modules/risk_engine/`, docs: AI_ML_DESIGN §7, DECISIONS, ROADMAP, SETUP, TESTING, ARCHITECTURE | §10 |
| 2026-11-28 | **Day 2: identity and multi-tenancy.** DB role separation and provisioning; identity migration with RLS; auth and session security; RBAC gate; business and invitation APIs; audit log; web sign-in and workspaces; NETRA-BEC decision; extension/CLI token design | `deploy/postgres/*`, `scripts/db/provision.sh`, `migrations/20261128000002_*`, `crates/netra-server/src/**`, `crates/netra-server/tests/**`, `web/src/**`, `.env.example`; docs: DECISIONS, DATABASE_SCHEMA, DATA_DICTIONARY, API_SPECIFICATION, THREAT_MODEL, TESTING, DEVELOPMENT_SETUP, ROADMAP, AI_ML_DESIGN, SYSTEM_ARCHITECTURE, AGENTS, CONTRIBUTING, README, CHANGELOG | §10 |
| 2026-11-28 | Extension "Could not reach the NETRA API": the backend was not running; classified popup errors added | `extension/src/{api,background,popup}.ts` | Extension 21 tests; real Chrome showed "Backend ready" (pre-fix build) |
| 2026-11-28 | Day 1 foundation: workspace, health endpoints, Compose, three client skeletons | `crates/**`, `web/**`, `extension/**` | 43 tests at the time |
| 2026-11-28 | Phase 0 documentation; Git on `main` tracking `origin/main` | root docs, `docs/**` | Links and Mermaid checked |
