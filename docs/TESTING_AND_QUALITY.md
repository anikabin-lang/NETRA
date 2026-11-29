# Testing and Quality Strategy

> **Status:** Approved strategy. **Latest run (Day 2, 2026-11-28):** Rust **81 passed / 0 failed** with the test
> database (`netra-server` 72: 35 unit, 13 auth API, 7 business API, 10 DB security, 7 health; `netra-cli` 9). Without
> the database: 49 passed, 32 skipped as DB-only. Web 26 passed; extension 21 passed. A browser E2E of the auth UI
> (18 checks) passed in installed Chrome. See CONTEXT.md.

## 1. Principles

- Every feature ships with tests; every bug fix ships with a regression test.
- Test real PostgreSQL for anything touching the database (RLS cannot be tested with mocks).
- Security properties (tenant isolation, authorisation, maker–checker, immutability) are tested explicitly, not assumed.
- **Report actual results.** Record what was run and the real outcome in CONTEXT.md. Never claim a pass that did not happen.
- Use synthetic data only.

## 2. Test pyramid

| Layer | Scope | Tools (planned) |
|---|---|---|
| Unit (Rust) | Rule functions, validators (IFSC/UPI/amount), normalisers, scoring combiner, domain logic, error mapping | `cargo test` |
| Database / integration (Rust) | Migrations, roles, RLS policies, grants, transactions | `#[ignore]`d tests run with `cargo test -- --include-ignored` against the separate **`netra_test`** database (D-028): migrated as `netra_migrator`, exercised as `netra_app`. Shared helpers live in `tests/common/mod.rs`. Tests create uniquely named data and never touch development data |
| API integration (Rust) | Axum router in-process: auth, CSRF, RBAC, validation, problem+json | `tower::ServiceExt::oneshot` / HTTP client against test server |
| Extraction | Parsers on fixture corpus; LLM adapter with recorded/mock provider; schema validation; injection corpus | `cargo test`, fixture files in `tests/fixtures/` |
| Web unit/component | API client, components, hooks, formatting (money, masking) | Vitest (adopted Day 1); React Testing Library when component tests are added |
| End-to-end | Demo scenarios through the browser | Today: a puppeteer-core script driving installed Chrome against the running stack (kept **outside** the repo, in the session scratchpad). Proposed: adopt Playwright in `web/` so it is reproducible |
| Extension | URL/config validation, API client, message passing, permission scope | Vitest (adopted Day 1) + build-time manifest checks + manual Chrome checklist |
| CLI | Argument parsing, JSON output schema | `cargo test` + `assert_cmd` (proposed, P2) |

## 3. Mandatory security test suites

| # | Suite | Status (Day 2) | Where |
|---|---|---|---|
| 1 | Tenant isolation (API + RLS) | **Implemented and passing** for all Day 2 tables: cross-tenant SELECT/UPDATE/INSERT denied, no-context fails closed, FORCE binds the owner, no context leak across pooled connections, cross-business API → 404 | `db_security.rs`, `business_api.rs` |
| 2 | Authorisation matrix | **Passing.** Unit test pins every cell; HTTP test covers each role × each Day 2 endpoint (+ outsider) | `rbac.rs`, `business_api.rs` |
| 3 | Maker–checker | **Passing (Day 3):** requester cannot verify or approve; verifier cannot approve; untrusted (post-request) contact refused; read-back mismatch refused; replay `409`; concurrent approvals → exactly one wins; DB CHECK blocks requester = verifier | `vendor_api.rs`, `vendor_db_security.rs` |
| 4 | Payment-method immutability | **Passing (Day 3):** trigger rejects detail updates even for the owner; `netra_app` lacks column privileges; illegal transitions refused; old version kept as `superseded`; rejection/cancel never touch the active method; ciphertext-only storage, unique nonces | `vendor_db_security.rs`, `vendor_api.rs`, `crypto` unit tests |
| 5 | AI cannot approve | **Passing (Day 3):** no code path from model output to any vendor/payment write; model findings are informational and excluded from the outcome (unit tests in both directions) | `business_context` unit tests, `vendor_api.rs` |
| 6 | Auth | **Passing:** Argon2id storage, identical login errors, rotation, expiry, idle timeout, revocation, logout, cookie attributes, CSRF/Origin, rate limiting, disabled accounts. *Not yet:* MFA replay (MFA deferred) | `auth_api.rs`, unit tests |
| 7 | Upload safety | Not applicable yet (Phase 4) | — |
| 8 | SSRF | Not applicable yet | — |
| 9 | Prompt injection | Not applicable yet (Phase 5) | — |
| 10 | Secrets in logs/responses | **Partially:** responses never contain password, hash or session token; audit metadata is stripped and checked. Log-capture tests not yet written | `auth_api.rs`, `business_api.rs`, `audit` unit test |
| 11 | Runtime DB role privileges | **Passing:** not superuser, no BYPASSRLS/CREATEROLE/CREATEDB, owns nothing, no DELETE/TRUNCATE, cannot alter schema, cannot tamper with audit logs, cannot `SET ROLE` | `db_security.rs` |

A passing test proves only the behaviour it exercises. For example, RLS tests cover the six Day 2 tables, not
future ones.

## 3a. ML evaluation (NETRA-BEC)

- Splits are by **scenario family**; `netra_bec.dataset` fails on scenario overlap and reports duplicates and
  nearest-neighbour similarity.
- Every run reports macro-F1, per-class precision and recall, the confusion matrix, false positives and negatives
  (fraud vs legitimate), calibration (ECE), and language and channel slices, against three baselines (untrained
  head, TF-IDF + logistic regression, majority class). Reports: `ml/reports/<run>/`.
- Rule: **numbers come only from the scripts' actual output**; checkpoints are chosen on validation, never on test;
  a test set inspected during development is reported as *not blind*.
- Latest (2026-11-28): v0.1 blind macro-F1 0.760; v0.2 (not blind) 0.875; TF-IDF 0.850 / 0.955. ONNX parity passed.
  See AI_ML_DESIGN §7.5–7.6.
- Rust: `risk_engine::classifier` has 4 unit tests (output validation, bounded signals, input checks).
- **Cross-model comparison rule:** only on byte-identical test files (SHA-256 checked), one metric implementation,
  thresholds tuned on validation, and contaminated (non-blind) splits excluded. Vision comparisons are paired, on
  held-out images, with exact McNemar tests. Latest: `ml/reports/model-comparison-v0.1/`,
  `ml/reports/netra-vision-v0.1/test60_comparison.json` (AI_ML_DESIGN §8).
- Status vocabulary for models: Trained / Evaluated (synthetic) / **Validated** (independent reviewed data). None is Validated.

## 3b. Gold dataset and shadow worker

- `cd ml && .venv/bin/python -m unittest discover -s tests -t .`: 43 tests (5 for the calibration workflow; 13 for the v1 gold schema, agreement and blind gate; 25 for taxonomy v2: schema/provenance/tiers, context checks, migration, group split and leakage audit, metrics, perturbations, annotation I/O and the offline annotator).
- `NETRA_PUPPETEER_CORE=<local puppeteer-core> node ml/tests/browser/annotator_e2e.mjs`: real-Chrome E2E of the offline annotator and calibration workflow (35 checks) on a temporary batch with test labels. puppeteer-core is not a project dependency.
- `cd ml && .venv/bin/python audit/verify_results.py --out reports/audit/verified_results.json`: recomputes every reported ML number from stored artefacts (all must MATCH).
- `cd ml/laya-eval && node --test worker/app.test.mjs`: 6 shadow-worker tests (stub model).
- `cargo test -p netra-server --lib risk_engine config`: contracts (adopted vs shadow), worker-URL/flag validation.
- Blind-test results may only come from `netra_gold.evaluate_gold` behind the gate (ml/gold/EVALUATION_PROTOCOL.md).
  Dry runs on drafts are labelled "not evidence".

## 4. Quality gates (verified locally 2026-11-28; CI not yet set up)

| Gate | Command (planned) |
|---|---|
| Rust formatting | `cargo fmt --all -- --check` |
| Rust lints | `cargo clippy --all-targets --all-features -- -D warnings` |
| Rust tests | `cargo test --workspace` |
| SQLx offline metadata current | `cargo sqlx prepare --check` (only if compile-time-checked queries and offline mode are adopted; not used yet) |
| Dependency audit | `npm audit` reported 0 vulnerabilities at install time; `cargo audit` is not installed yet |
| Web lint / types / tests / build | `cd web && npm run lint && npm run typecheck && npm test && npm run build` |
| Extension types / tests / build | `cd extension && npm run typecheck && npm test && npm run build` |
| E2E | `npx playwright test` (not set up yet) |

CI provider/configuration: not yet decided (GitHub Actions is the likely default given the GitHub remote; requires approval).

## 5. Test data

- Synthetic businesses, vendors, emails, invoices from [DEMO_PLAN.md](DEMO_PLAN.md).
- Domains use the reserved `.example` TLD; IFSCs use the fictional `TEST` bank prefix; phone numbers are clearly fictional placeholders.
- Fixtures live alongside tests; no real customer data ever enters the repository.

## 6. Definition of done

- Code + tests merged on `main` locally; checks pass (actual output recorded).
- API/DB/architecture docs updated if affected.
- CONTEXT.md updated; CHANGELOG.md updated if significant.
- No new warnings, secrets, or TODOs without a tracking note in CONTEXT.md.

## 7. Error handling expectations

- Rust: `thiserror` domain errors per module; one `ApiError` type maps them to RFC 9457 responses; `anyhow` only in binaries/tests.
- No panics on user input; no `unwrap()` outside tests and proven invariants.
- External calls have timeouts and typed failure modes; retries only for idempotent operations with backoff.
- Worker failures are recorded on the job and evidence with sanitised error codes.

### ML and evidence pipeline tests (2026-11-29)

| Suite | Command | Count |
|---|---|---|
| ML (taxonomy, calibration, NETRA-BEC v3 incl. real bundle load) | `cd ml && HF_HUB_OFFLINE=1 .venv/bin/python -m unittest discover -s tests -t .` | 52 |
| Document worker (fields, limits, QR, EML, HTTP, model integrity, shutdown) | `cd ml/doc && PYTHONPATH=. .venv/bin/python -m unittest discover -s tests -t .` | 18 |
| NETRA-BEC worker (+ real-model parity when `NETRA_BEC_MODEL_DIR` is set) | `cd ml/netra-bec-worker && node --test test/*.test.mjs` | 11 |
| Rust incl. `model_advisory` and `evidence_advisory` (mock workers) | `cargo test --workspace -- --include-ignored` | 103 |
| Live browser E2E (running stack, real inference) | `node web/e2e/evidence-e2e.mjs` | 16 checks |
| OCR fixture evaluation (CER/WER/fields) | `ml/doc/fixtures/evaluate_ocr.py` | report |

### Compliance audit suites (2026-11-29; actual results)

| Suite | Command | Result |
|---|---|---|
| Rust (incl. new `health::responses_carry_defensive_security_headers`) | `cargo test --workspace -- --include-ignored` | **140 passed** |
| Rust coverage | `cargo llvm-cov --workspace --summary-only -- --include-ignored` | lines 82.04%, functions 80.35% |
| Document worker (+ `ModelIntegrity` 3, `GracefulShutdown` 1) | `cd ml/doc && PYTHONPATH=. .venv/bin/python -m unittest discover -s tests` | **18 passed** (68% statements) |
| NETRA-BEC worker (+ `pinning.test.mjs`) | `NETRA_BEC_MODEL_DIR=../artifacts/netra-bec-0.3.2 node --test --experimental-test-coverage test/*.test.mjs` | **11 passed** (94.8% lines) |
| Accessibility E2E (axe WCAG 2.0–2.2 A/AA + keyboard + 390 px reflow, 20 page states) | `NETRA_PUPPETEER_CORE=… node web/e2e/a11y-e2e.mjs` | **47/47**, 0 axe violations |
| Evidence E2E | `NETRA_PUPPETEER_CORE=… FIXTURES=../ml/doc/fixtures/generated node web/e2e/evidence-e2e.mjs` | 16/16 |
| Vendor demo E2E | `NETRA_PUPPETEER_CORE=… node web/e2e/vendor-demo-e2e.mjs` | 40/40 |
| Submission gate (size < 8 MiB, forbidden files, secrets in files + history, one branch) | `python3 scripts/compliance/submission_check.py` | PASS |
| Dependency audits | `cargo audit`; `npm audit` (web, extension, BEC worker); `uvx pip-audit` (doc, ML lock) | 0 vulnerabilities (chrono unmaintained warning) |

### Vendor Intelligence tests (Day 3, 2026-11-29; actual results)

| Suite | Result |
|---|---|
| `cargo test --workspace -- --include-ignored` | **139 passed, 0 failed**: server unit 78 (+25: crypto 6, normalise 6, observe 3, business_context 7, config 1, vendors 2), auth 13, business 7, db_security 10 (unchanged), evidence 2, health 7, model 2, **vendor_api 8**, **vendor_db_security 3**, CLI 9 |
| `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -D warnings` | clean |
| Migration | fresh apply (rolled back in a scratch schema: 13 tables, 11 with forced RLS) and upgrade of the existing dev and test databases |
| Web | Vitest **38 passed** (+8 `vendors.test.ts`); tsc, eslint and `next build` clean |
| Live demo (`web/e2e/vendor-demo-e2e.mjs`, real workers, test DB) | **40/40** |
| Evidence E2E regression | **16/16** |
| Log scan | 0 hits for account numbers or message content across the backend, both workers and Next.js logs |
| Regression | Extension 21, ML 52, document worker 14, NETRA-BEC worker 10: all pass |
| Not covered | Approval policies (not built); CSV import (not built); Safari/Firefox; load tests; KMS |
