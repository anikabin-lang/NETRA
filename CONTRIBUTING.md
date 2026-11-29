# Contributing to NETRA

Thank you for contributing. NETRA handles sensitive financial and security workflows, so correctness,
security and honest documentation matter more than speed. Coding agents must also follow [AGENTS.md](AGENTS.md).

## 1. Before you start

1. Read [CONTEXT.md](CONTEXT.md) for the current state and next task.
2. Read the relevant docs ([docs/README.md](docs/README.md)) and [docs/DECISIONS.md](docs/DECISIONS.md).
3. Check `git status` and recent history. Inspect existing code before adding new code.

## 2. Code organisation (see [SYSTEM_ARCHITECTURE.md §9](docs/SYSTEM_ARCHITECTURE.md#9-repository-layout-implemented-day-1-d-019-d-021))

| Path | Contents |
|---|---|
| `crates/netra-server/` | Axum API (the modular monolith). Platform code at `src/` root; product modules in `src/modules/` (`auth`, `businesses`, `vendors`, `evidence`, `extraction`, `risk_engine`, `threat_graph`, `payments`, `incidents`, `audit`) |
| `crates/netra-cli/` | `netra` CLI (Clap + reqwest); `src/client.rs` is the reusable API client |
| `migrations/` | SQLx migrations |
| `web/` | Next.js application |
| `extension/` | Chrome MV3 extension |
| `ml/` | Offline Python experiments only |
| `compose.yaml` | Local PostgreSQL (repo root) |
| `docs/` | Documentation |

A module starts as a single file (`src/modules/vendors.rs`). When it grows, split it into `vendors/` with `mod.rs` (public
interface), `routes.rs` (Axum handlers), `service.rs` (business logic), `repo.rs` (SQLx queries), `model.rs` (types) and
`error.rs`. Handlers stay thin; logic lives in services.

## 3. Naming conventions

| Item | Convention | Example |
|---|---|---|
| Rust modules, functions, variables | `snake_case` | `create_change_request` |
| Rust types, traits, enums | `PascalCase` | `VendorChangeRequest`, `LlmProvider` |
| Constants | `SCREAMING_SNAKE_CASE` | `MAX_UPLOAD_BYTES` |
| DB tables | plural `snake_case` | `vendor_payment_methods` |
| DB columns | `snake_case`; FKs `<entity>_id`; money `*_minor` | `amount_minor` |
| JSON fields | `snake_case` | `processing_status` |
| API paths | lowercase, plural, hyphenated | `/change-requests` |
| Env vars | `NETRA_` + `SCREAMING_SNAKE_CASE` | `NETRA_BIND_ADDR` |
| TS components | `PascalCase.tsx`; hooks `useThing.ts` | `RiskFactorList.tsx` |
| Rule codes | `R-<AREA>-<NNN>`; AI signals `A-<SIG>` | `R-PAY-001` |
| Migrations | `<timestamp>_<description>.sql` (SQLx default) | `20261201120000_create_users.sql` |
| Audit actions | dotted `<module>.<object>.<verb>` | `vendor.change_request.approved` |

## 4. Rust standards

- `cargo fmt`; `cargo clippy -- -D warnings`.
- Errors: `thiserror` per module, mapped once to RFC 9457 at the API edge; `anyhow` only in binaries/tests.
- No `unwrap()`/`expect()` outside tests or documented invariants; no panics on user input.
- Newtypes for IDs and money (`BusinessId(Uuid)`, `Paise(i64)`); validate at construction.
- SQL only through SQLx with bound parameters; prefer compile-time checked queries (`query!`/`query_as!`).
- Every business-data query runs inside a transaction with tenant context set (see [DATABASE_SCHEMA.md §2](docs/DATABASE_SCHEMA.md#2-database-roles-and-row-level-security)).
- Secrets wrapped in types that redact on `Debug`; never log them.
- Async: no blocking calls on Tokio runtime threads (use `spawn_blocking` for CPU-heavy work).
- Public module interfaces documented with `///` doc comments.

## 5. TypeScript / web standards

- `strict` TypeScript; avoid `any`.
- Never render evidence content as HTML; never use `dangerouslySetInnerHTML` with untrusted data.
- Money formatted from minor units with the Indian numbering system (₹1,25,000.50); no float arithmetic.
- UI must clearly label provenance (verified / pending / extracted / AI-inferred).
- Lint: `npm run lint` (Next.js ESLint config). Typecheck: `npm run typecheck`. Tests: Vitest (`npm test`).

## 6. API and database conventions

See [API_SPECIFICATION.md §1](docs/API_SPECIFICATION.md#1-conventions) and [DATABASE_SCHEMA.md §1](docs/DATABASE_SCHEMA.md#1-conventions).
Any change to endpoints or schema must update those documents in the same change.

## 7. Testing

See [docs/TESTING_AND_QUALITY.md](docs/TESTING_AND_QUALITY.md). Minimum: unit tests for logic, DB tests for queries and RLS,
authorisation tests for every new endpoint. Report real results.

## 8. Documentation

- Update CONTEXT.md after every meaningful task (what/why/files/decisions/tests/remaining/next).
- Update affected technical docs and CHANGELOG.md for significant changes.
- Use status labels: Proposed, Approved, In Progress, Implemented, Verified, Deferred.
- Mermaid diagrams must render on GitHub; avoid reserved words as node IDs (e.g. `graph`, `end`).
- Mark unknowns as open decisions in [docs/DECISIONS.md](docs/DECISIONS.md); never invent facts.

## 9. Git workflow

- **Single branch: `main`.** No feature, development, release or temporary branches. No pull requests.
- **Commits only when the project owner explicitly asks.** Commit messages: imperative mood, concise subject (≤ 72 chars),
  optional scope prefix, e.g. `vendors: add versioned payment methods`.
- **Pushes only when the project owner explicitly asks**, only to `origin/main`, never force-push.
- Never commit secrets, `.env` files or real data.
- Never use destructive Git commands (`reset --hard`, `clean -fd`, force-push, history rewrites) as shortcuts.

## 10. Review expectations

Because there are no pull requests, review happens on the local diff before a requested commit. Checklist:

- [ ] Scope matches the task; no unrelated changes.
- [ ] Tenant isolation: `business_id` scoping + RLS + membership/role checks.
- [ ] No AI path can verify/approve/change trusted financial data.
- [ ] No floats for money; no secrets in code or logs.
- [ ] Input validation and error mapping present.
- [ ] Tests added and actually run; results recorded.
- [ ] Docs (API/DB/architecture/CONTEXT/CHANGELOG) updated.
- [ ] New dependencies justified.
