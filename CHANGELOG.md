# Changelog

All notable changes to NETRA are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project will use
[Semantic Versioning](https://semver.org/) once releases begin.

This file records notable changes. For the current project state and next task, see [CONTEXT.md](CONTEXT.md).

## [Unreleased]

### Added
- 2026-11-29: **Hackathon compliance audit** (no new product features). `docs/HACKATHON_COMPLIANCE.md`,
  `docs/SUBMISSION_READINESS.md`, `scripts/compliance/submission_check.py` (size, forbidden-file, secret and branch gate),
  `deploy/cloudrun/` (Dockerfiles, sidecar service, migration job, pinned model manifest, OCR checksums; D-048 Proposed),
  `web/e2e/a11y-e2e.mjs` (axe + keyboard + reflow). Security headers on backend and web. Model checksum pinning
  (NETRA-BEC) and OCR model verification. Accessibility fixes (landmarks, headings, contrast, reflow, announcements).

### Fixed
- 2026-11-29: Document worker now shuts down gracefully after OCR has run (PaddlePaddle replaced the SIGTERM handler).
- 2026-11-29: README statuses and AI description corrected (no LLM extraction exists; UI exists).

- 2026-11-29: **Day 3: Vendor Intelligence Engine** (D-045 to D-047).
  - Migration `20261129000003_vendor_intelligence`: 7 tenant tables with forced RLS, composite tenant foreign keys, immutability
    triggers and least-privilege grants.
  - `crate::crypto`: AES-256-GCM (random nonce, key versions, AAD) and per-business HMAC fingerprints.
  - Vendors, contacts, domains (IDN, exact or label-boundary matching, public-mail refusal).
  - Versioned payment methods through a maker-checker workflow (three people, trusted-channel verification, read-back,
    atomic approval, expiry), plus payment history with corrections and duplicate-invoice detection.
  - Business-context rules on both advisory endpoints, which now return `business_context.status = evaluated` and
    `risk_assessment.status = rules_only`.
  - Web: vendor dashboard and directory, vendor detail tabs, approval inbox, Business context section in Message check.
  - Tests: Rust 139, web 38, live demo 40/40.
- 2026-11-29: **NETRA-BEC 0.3.2 and local document intelligence** (D-041 to D-044). Advisory only; not adopted; no
  human labels.
  - Interrupted checkpoint recovered (SHA-256 `5760b8b2…`) and preserved read-only. Memory-safe trainer: fixed
    padding, MPS caps, memory guard, atomic metadata and checkpoints.
  - Shared XLM-R model trained and selected on validation. Exported as safetensors + single-file ONNX (parity 5.4e-5)
    and served by the Node worker (JS parity exact).
  - TREC-07 held-out: AUPRC 0.989, false alarms 0.89%, missed 19.2%.
  - `ml/doc` document worker: native PDF text, PaddleOCR (en + Devanagari), OpenCV QR, field candidates with
    provenance and masked account numbers, EML attachments. 14 tests; OCR fixture evaluation.
  - `POST /businesses/{id}/advisory/evidence` plus the web "Upload evidence" mode. Rust validates worker output;
    2 integration tests; live browser E2E 16/16.
  - Evaluated, not integrated: PaddleOCR-VL-1.6 (MLX), DINOv2.
- 2026-11-29 — Human annotation calibration sprint (preparation only; **no human annotations exist yet**):
  - `ml/calibration/`:
    - taxonomy approval sheet with issues T1–T11 (P-017 still pending);
    - reviewer instructions;
    - batch `calib-01` (30 drafts; en/hi-Latn/hi; 16 families) with two isolated reviewer packets
      (opaque IDs, no proposals).
  - `netra_gold.calibration`: select, packets, strict import, gated adjudication with anonymous Review A/B, original
    annotations never overwritten, append-only audit log, quality report (per-label κ, distributions, confusions,
    adjudication outcomes).
  - `netra_gold.gaps`, `ml/HUMAN_AUTHORING_WORKLIST.md`, `ml/TRAINING_READINESS.md`.
  - Real-Chrome E2E for the annotator (`ml/tests/browser/annotator_e2e.mjs`, 35 checks) and 5 unit tests.
- 2026-11-29 — ML foundation (D-040, P-017, P-018, OD-24). **No human labels exist; no model is production-ready.**
  - `ml/ML_AUDIT.md`: every reported result re-verified (`ml/audit/verify_results.py`, 8/8 match); family-grouped CIs
    show the synthetic test cannot rank models or measure false positives; no cross-split leakage; v1 indicator
    suggestions leaked context.
  - Taxonomy v2 (`ml/NETRA_ML_TAXONOMY.md`, `netra_gold/taxonomy_v2.json`; Rust `contracts::taxonomy_v2` + parity test).
  - `netra_gold`: v2 schema (provenance, tiers, group keys, proposed-vs-gold), context checks, v1→v2 migration
    (`gold/drafts/nfmd-v2-drafts.jsonl`, proposed labels only), dedup, group split + leakage audit, metrics with
    group-bootstrap CIs, adversarial perturbations, annotation CSV/JSONL I/O with kappa and adjudication, offline
    annotation page. 25 new tests (38 total).
  - `ml/GOLD_DATASET_PLAN.md` (public datasets checked at source; none admissible yet), `ml/EXPERIMENT_PLAN.md`
    (XLM-R vs IndicBERT v2 `MLM-only`, MIT, pinned; multi-task vs separate), `netra_bec/multitask.py` + configs
    (smoke-tested only).
- 2026-11-29 — ML evaluation foundation (D-036 to D-039):
  - NETRA-BEC task reformulated (intent + manipulation indicators; fraud decided with business context in Rust).
  - `ml/gold/` + `ml/netra_gold/`: NFMD Gold v1 guidelines, schema validator, annotation CLI, agreement/adjudication,
    sealed and gated blind test, pre-registered protocol, evaluation harness, 318 Claude drafts (unreviewed), 13 tests.
  - `ml/laya-eval/worker/`: Laya shadow worker (private, token, strict schema, queue/timeout, no evidence logging), 6 tests.
  - `netra-server`: `risk_engine::contracts` (model registry, `AdoptedSignal` vs `ShadowRecord`, extraction and context
    types) and the `NETRA_LAYA_SHADOW_ENABLED` flag (default off).
  - `ml/netra_bec/linear_sweep.py`, `ml/vision/reliability.py` (field reliability with Wilson intervals).

### Fixed
- 2026-11-29: Generated labels: URGENT-UPI and REMINDER-UPI relabelled by taxonomy precedence (`netra-aug-1.1`).
  Field rules: invoice-number fragments are no longer read as dates; Sub-total is no longer read as Total; Devanagari
  label matching works. Bundle loading accepts `training_config.json`.
- 2026-11-29 — Offline annotator: the first click on a record number after typing a note was lost (the navigator
  was rebuilt mid-click). Found by the browser E2E test.
- 2026-11-29 — NETRA-Vision bank-change accuracy for the adapter is 81.7% (49/60), previously misreported as 83.3%.
- 2026-11-28 — Model validation round (D-032 to D-035):
  - `ml/laya-eval/`: isolated evaluation of `@receptron/laya` 0.2.0 (English ONNX bundle, pinned revision) on Node
    26, plus the multilingual checkpoint via the official Python reference. Truncation check and scorer included.
    **Not adopted**: zero-shot macro-F1 0.527 / 0.338 against TF-IDF 0.850 and NETRA-BEC v0.1 0.760 on the identical split.
  - `ml/reports/model-comparison-v0.1/`: one-protocol comparison with per-language slices, latency and memory
    (`netra_bec/benchmark.py`). NETRA-BEC v0.1 ONNX export verified.
  - NETRA-Vision 60-image paired benchmark (`compare_vision.py`): adapter better overall (p<0.001) but worse at
    account-number reading. Not adopted for beneficiary extraction.
- 2026-11-28 — AI model strategy (D-029 to D-031):
  - `ml/`: isolated uv environment (Python 3.12, PyTorch MPS). NETRA Financial Fraud Dataset generator (synthetic,
    scenario-level splits, v0.1 and v0.2), dataset card and labelling guide, schema and leakage validation, training,
    evaluation (with baselines) and ONNX export scripts, and reports.
  - NETRA-BEC (fine-tuned XLM-RoBERTa Base) trained locally on an Apple M2 (16 GB). v0.2 test macro-F1 0.875 (not
    blind) against a TF-IDF baseline at 0.955; 42% legitimate false-alarm rate. Not production-ready. ONNX export
    and tokenizer parity verified.
  - `netra-server`: `risk_engine::classifier`, a `TextClassifier` trait with output validation and bounded
    `M-BEC-*` signals (interface only; no model wired in).
  - NETRA-Vision feasibility: MLX-VLM 0.8.1 LoRA on Qwen3.5-2B-4bit (Apache-2.0); a 100-iteration adapter trained
    (peak 3.5 GB) and evaluated on 12 synthetic images.
- 2026-11-28 — Day 2: identity, authentication and multi-tenancy (Phase 2):
  - Database role separation: `netra_migrator` (schema owner and migrations) and a restricted `netra_app` runtime role,
    provisioned by `scripts/db/provision.sh` (`deploy/postgres/*.sql`). The server refuses privileged runtime roles.
    New `netra-server migrate` subcommand. Separate `netra_test` database for tests.
  - Migration `20261128000002_identity_tenancy.sql`: users, businesses, business_memberships, auth_sessions,
    invitations, audit_logs; RLS (ENABLE + FORCE) with transaction-local tenant context; least-privilege grants.
  - Endpoints: `POST /api/v1/auth/{register,login,logout}`, `GET /api/v1/auth/me`, `POST/GET /api/v1/businesses`,
    `GET /api/v1/businesses/{id}`, `GET …/members`, `POST …/invitations`, `GET …/audit-logs`, `POST /api/v1/invitations/accept`.
  - Argon2id passwords, opaque hashed session tokens, HttpOnly cookies (`__Host-` and `Secure` in production),
    CSRF token + Origin allow-list, login/registration rate limits, central RBAC matrix and authorization gate,
    append-only audit logging.
  - Web: login and registration pages, protected app layout (`proxy.ts` + session provider), workspace list,
    create and join workspace, workspace page with members and invitations, sign-out.
  - Docs: NETRA-BEC domain classifier direction (D-027), extension/CLI token design (P-016), decisions D-024 to D-028.
- 2026-11-28 — Day 1 foundation (Phase 1):
  - Cargo workspace (Rust 1.100.1, edition 2024) with `netra-server` and `netra-cli`.
  - `netra-server`: env configuration with validation and secret redaction, `tracing` logs (pretty/JSON), request-ID
    and timeout middleware, RFC 9457 errors, SQLx PostgreSQL pool, embedded migrations, graceful shutdown, and
    `GET /health/live` and `GET /health/ready`. Empty module boundaries for all ten backend modules.
  - Baseline migration `20261128000001_baseline.sql` (enables `citext`).
  - `compose.yaml` for local PostgreSQL 18.7 (`.env`-driven, persistent volume, health check, localhost port 5433) and `.env.example`.
  - `netra` CLI: Clap interface, reusable `ApiClient`, and `health` command (text/JSON output).
  - Web app: Next.js 16 + TypeScript + Tailwind CSS 4 + shadcn/ui, app shell, dashboard with live backend status,
    API client, `/netra-api` rewrite proxy, Vitest tests.
  - Chrome MV3 extension skeleton: popup, background service worker, on-demand selection content script,
    configurable API URL, build-time manifest checks, Vitest tests.
  - Decisions D-017 to D-023 and P-008 to P-011.
- 2026-11-28 — Project documentation foundation (Phase 0):
  - Root documents: README, CLAUDE.md (imports AGENTS.md), AGENTS.md, CONTEXT.md, CONTRIBUTING, SECURITY, CHANGELOG.
  - `docs/`: project charter, product requirements, personas and workflows, system architecture, database schema,
    data dictionary, API specification, AI/ML design, threat model, testing strategy, development setup,
    roadmap, demo plan, decision log, and ADR-0001 (Rust modular monolith).
  - `.gitignore` covering Rust, Node/Next.js, environment files and local tooling.
- Git repository initialised on `main`, tracking `origin/main` (GitHub). No application code yet.

### Fixed
- 2026-11-28 — Extension popup showed "Could not reach the NETRA API at http://127.0.0.1:8080". **Root cause:** the
  backend was not running (nothing listened on 127.0.0.1:8080); the manifest, URL and host permissions were correct.
  Every failure also collapsed into that one message. The popup now distinguishes backend not running, database
  unavailable, timeout, network error, 401, 403, missing host permission, non-NETRA response and other HTTP errors,
  and shows the start command. The service worker checks host permission before calling the API.
- The extension Settings flow now calls `chrome.permissions.request` as the first await, preserving the user gesture,
  and handles origins not declared in the manifest instead of failing silently.

### Changed
- `users`/`businesses` column names follow the Day 2 brief (`name`, `account_status`, `business_name`, `business_type`,
  `business_metadata`). `DATABASE_URL` now must use the restricted `netra_app` role; migrations need `MIGRATOR_DATABASE_URL`.
- Web routes are split into `(auth)` (login, register) and `(app)` (signed-in) groups; the dashboard moved to `(app)/page.tsx`.
- Backend module names are now `auth`, `businesses`, `risk_engine` and `threat_graph`, replacing `identity`, `risk` and `graph` (D-022).
- The planned `netra-domain` crate was dropped (D-019); `compose.yaml` lives at the repository root.
- Replaced the one-line placeholder `README.md` from GitHub's initial commit with the full project README.
