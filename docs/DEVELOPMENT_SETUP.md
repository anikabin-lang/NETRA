# Development Setup

> Commands are labelled **Verified** (actually run successfully in this repository, with the date) or
> **Pending** (expected, not yet run). Update the labels when that changes.

## 1. Environment (recorded 2026-11-28)

| Tool | Version observed | Notes |
|---|---|---|
| macOS (arm64) | 26.4.1 | Development host |
| Git | 2.50.1 | |
| rustup | 1.29.3 | Installed in `~/.cargo/bin` |
| Rust (`rustc`, `cargo`) | **1.100.1** | Pinned by `rust-toolchain.toml`, with rustfmt and clippy |
| Node.js | v26.7.0 | Web and extension |
| npm | 11.19.0 | |
| Docker Engine / CLI | 29.2.1 | Docker Desktop must be running |
| Docker Compose | v5.0.2 | |
| PostgreSQL (container) | 18.7 (`postgres:18.7-alpine`) | Via `compose.yaml` |
| `psql` (host) | Not installed | Use `docker compose exec` instead (see §4) |

> **PATH note:** on the current machine, `~/.cargo/bin` is **not** on the shell `PATH`, so `cargo` is not found
> by default. Fix this once by adding `. "$HOME/.cargo/env"` to `~/.zshrc`, or prefix commands with
> `PATH="$HOME/.cargo/bin:$PATH"`.

## 2. First-time setup (Verified 2026-11-28)

```sh
git clone https://github.com/anikabin-lang/NETRA.git
cd NETRA
cp .env.example .env            # replace every replace-with-* placeholder; three DIFFERENT passwords:
                                #   NETRA_DB_PASSWORD (container superuser), NETRA_MIGRATOR_DB_PASSWORD,
                                #   NETRA_APP_DB_PASSWORD. Use the same values inside the four *_DATABASE_URL lines
docker compose up -d --wait     # starts PostgreSQL and waits for its health check
scripts/db/provision.sh         # creates roles netra_migrator + netra_app and the netra_test database (idempotent)
```

`rust-toolchain.toml` makes rustup select Rust 1.100.1 automatically inside the repository.

**Upgrading an existing Day 1 database:** run `scripts/db/provision.sh` once. It creates the roles, hands
`_sqlx_migrations` to `netra_migrator` and tightens grants, without deleting any data or volumes. Then point
`DATABASE_URL` at `netra_app` and add `MIGRATOR_DATABASE_URL`. The server refuses to start while `DATABASE_URL` still
uses the superuser.

## 3. Backend: `netra-server` (Verified 2026-11-28)

```sh
cargo run -p netra-server            # = `serve`; applies migrations as netra_migrator if NETRA_RUN_MIGRATIONS=true,
                                     #   verifies that the runtime role is restricted, then listens on 127.0.0.1:8080
cargo run -p netra-server -- migrate # apply migrations only, then exit (production-style workflow)
curl -i http://127.0.0.1:8080/health/ready
```

Stop with Ctrl+C (or SIGTERM). The server finishes in-flight requests, closes the pool and exits with code 0.
If startup fails with "refusing to start: the DATABASE_URL role … is a superuser", `DATABASE_URL` is not using
`netra_app`.

## 4. Database

| Task | Command | Status |
|---|---|---|
| Start / wait healthy | `docker compose up -d --wait` | Verified |
| Status | `docker compose ps` | Verified |
| Stop (keep data) | `docker compose stop` | Verified |
| Destroy data | `docker compose down -v` | Pending (destructive; not run) |
| Apply migrations | Automatic at server start when `NETRA_RUN_MIGRATIONS=true`, or `cargo run -p netra-server -- migrate` (both use `MIGRATOR_DATABASE_URL`) | Verified |
| Provision roles / test DB | `scripts/db/provision.sh` | Verified (run twice, idempotent) |
| Inspect as superuser | `docker compose exec postgres sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB"'` | Verified |

**Migrations** live in `migrations/` as `<YYYYMMDDHHMMSS>_<description>.sql`. They are embedded into `netra-server`
at compile time (`sqlx::migrate!`) and tracked in the `_sqlx_migrations` table. Migrations are forward-only;
never edit one that has been applied in a shared environment. `sqlx-cli` is **not installed** and not required yet.
If it is needed later: `cargo install sqlx-cli --no-default-features --features rustls,postgres` (Pending).

The local host port defaults to **5433**, because another project on this machine uses 5432. Change it with
`NETRA_DB_PORT` and update `DATABASE_URL` to match.

## 5. Environment variables

Defined in `.env.example` (placeholders only). The real `.env` is git-ignored.

| Variable | Used by | Default | Purpose |
|---|---|---|---|
| `NETRA_DB_NAME` / `NETRA_DB_USER` / `NETRA_DB_PASSWORD` | compose, provision script | `netra` / `netra` / **required** | Container superuser (used only by `scripts/db/provision.sh`) |
| `NETRA_DB_PORT` | compose | `5433` | Host port (bound to 127.0.0.1 only) |
| `NETRA_MIGRATOR_DB_PASSWORD`, `NETRA_APP_DB_PASSWORD` | provision script | **required**, 16+ chars, different | Passwords for `netra_migrator` / `netra_app` |
| `NETRA_TEST_DB_NAME` | provision script | `netra_test` | Database for automated tests |
| `DATABASE_URL` | server | **required** | Runtime connection as **`netra_app`**. Secret |
| `MIGRATOR_DATABASE_URL` | server | required if migrating | Connection as `netra_migrator`; must differ from `DATABASE_URL`. Secret |
| `NETRA_ENV` | server | `development` | `development` or `production`. Production requires secure cookies and explicit HTTPS origins, and never returns invitation tokens |
| `NETRA_BIND_ADDR` | server | `127.0.0.1:8080` | Listen address |
| `NETRA_LOG_FORMAT` | server | `pretty` in dev, `json` in prod | Log output |
| `NETRA_REQUEST_TIMEOUT_SECS` | server | `30` (1–300) | Request timeout |
| `NETRA_DB_MAX_CONNECTIONS` | server | `10` (1–100) | Pool size |
| `NETRA_DB_ACQUIRE_TIMEOUT_SECS` | server | `5` (1–60) | Pool acquire timeout |
| `NETRA_RUN_MIGRATIONS` | server | `false` (`true` in `.env.example`) | Apply migrations at startup |
| `NETRA_COOKIE_SECURE` | server | `true` in prod, `false` in dev | `true` → `__Host-netra_session` + `Secure` |
| `NETRA_ALLOWED_ORIGINS` | server | dev: `http://localhost:3000,http://127.0.0.1:3000`; **required** in prod | Exact origins allowed to make cookie-authenticated state changes |
| `NETRA_SESSION_TTL_SECS` | server | `43200` (12 h) | Absolute session lifetime |
| `NETRA_SESSION_IDLE_TIMEOUT_SECS` | server | `7200` (2 h) | Idle timeout (≤ TTL) |
| `NETRA_TEST_DATABASE_URL`, `NETRA_TEST_MIGRATOR_DATABASE_URL` | tests | required for DB tests | `netra_app` / `netra_migrator` on `netra_test` |
| `RUST_LOG` | server | `netra_server=info,tower_http=info,sqlx=warn` | Log filter |
| `NETRA_API_URL` | CLI, web | `http://127.0.0.1:8080` | Backend base URL (the web app reads it from `web/.env.local`) |
| `NETRA_API_TOKEN` | CLI | unset | Future personal API token (not issued yet) |

Planned for later phases: `NETRA_ENCRYPTION_MASTER_KEY`,
`NETRA_FINGERPRINT_KEY`, `NETRA_OBJECT_STORE_*`, `NETRA_CLAMAV_ADDR`, `NETRA_LLM_*`, `NETRA_SMTP_URL`,
`NETRA_MAX_UPLOAD_BYTES`.

## 6. CLI: `netra` (Verified 2026-11-28)

```sh
cargo run -p netra-cli -- --help
cargo run -p netra-cli -- health                  # exit 0 if ready, 1 otherwise
cargo run -p netra-cli -- health --output json
```

## 7. Web app (Verified 2026-11-28)

```sh
cd web
npm install
cp .env.example .env.local      # optional
npm run dev                     # http://localhost:3000 (backend must be running)
```
Production check: `npm run build && npx next start -p 3000` (Verified). See [web/README.md](../web/README.md).

Use **http://localhost:3000** or **http://127.0.0.1:3000**. Both are in the default `NETRA_ALLOWED_ORIGINS`; any
other origin gets `403` on sign-in. Flow: `/register` (optionally create a workspace) → `/` workspaces → open a
workspace → invite (owner/admin; the invitation code is shown in development because email is not set up) → the
invitee registers with that email and pastes the code under "Join with an invitation".

## 8. Browser extension

```sh
cd extension
npm install
npm run build                   # tsc + copy static files + manifest checks → extension/dist/
```

**The backend must be running** for the popup to show a healthy status. The extension does not start it:

```sh
docker compose up -d --wait     # PostgreSQL (repo root)
cargo run -p netra-server       # API on http://127.0.0.1:8080, keep this terminal open
```

Load it in Chrome: `chrome://extensions` → enable **Developer mode** → **Load unpacked** → select `extension/dist`.
After every `npm run build`, click the extension's **reload** icon on `chrome://extensions`, then reopen the popup.

### Manual verification checklist (real Chrome)

| # | Step | Expected popup status |
|---|---|---|
| 1 | Backend running, open popup | Green: "Backend ready (v0.1.0, database up) at http://127.0.0.1:8080" |
| 2 | Stop the backend (Ctrl+C), click **Refresh** | Red: "The NETRA backend is not running at http://127.0.0.1:8080. Start it … cargo run -p netra-server" |
| 3 | Start the backend, then `docker compose stop postgres`, click **Refresh** | Amber: "Backend is running … but its database is unavailable" (then `docker compose start postgres`) |
| 4 | Settings → enter `http://127.0.0.1:9000` → Save | "NETRA can only connect to https:// servers or the local development API …" (no permission prompt) |
| 5 | Select text on a normal web page, popup → **Read selection** | "Selected N characters: …" (nothing is sent to the backend) |

Status: the build, unit tests and manifest checks are Verified (2026-11-28). The user loaded the extension in
real Chrome and saw step 2's situation (old generic wording) while the backend was stopped. **The checklist above
has not yet been run in real Chrome after the fix.**

### Popup status messages

| Status | Meaning | Typical fix |
|---|---|---|
| Backend ready | `/health/ready` returned 200 | — |
| Database unavailable | Backend answered 503, `database: down` | `docker compose up -d --wait` |
| Backend not running | Connection to a local API URL failed | `cargo run -p netra-server` |
| Network error | Remote API unreachable (DNS, TLS, offline) | Check the URL and network |
| Timeout | No response within 5 s | Check that the backend isn't hung |
| Sign-in required / refused | HTTP 401 / 403 (future authenticated endpoints) | Sign in / check permissions |
| Not allowed to contact … | Extension lacks host permission for the configured origin | Save the API URL in Settings again to grant it |
| Not a NETRA API | Something else answered on that URL/port | Fix the API URL or port |
| Background service not responding | The popup could not reach the service worker | Reload the extension |

## 9. ML environment (offline; Verified 2026-11-28)

Isolated in `ml/` with uv (Python 3.12; the system Python 3.14 is not used). Nothing is installed globally and the
Rust toolchain is untouched. Commands are in [ml/README.md](../ml/README.md).

| Item | Observed |
|---|---|
| Hardware | Apple **M2** (4P+4E CPU, 10-core GPU), 16 GB unified memory, about 161 GB free disk |
| `ml/.venv` | Python 3.12.16, torch 2.15.0 (MPS **available**), transformers 5.24.1, datasets 5.2.0, scikit-learn 1.9.1, onnx 1.23.2, onnxruntime 1.32.0 |
| `ml/vision/.venv` | mlx 0.32.5, mlx-vlm 0.8.1 (pinned in `ml/vision/requirements.txt`) |
| Model cache | `HF_HOME=ml/.hf-cache` (git-ignored): xlm-roberta-base 1.1 GB, Qwen3.5-2B-4bit 1.7 GB |
| Memory during NETRA-BEC training | MPS driver about 8.2 GB; swap was already about 3.3 GB in use with Docker, backend and Next.js running. Do not run two heavy ML jobs at once |

## 10. Quality checks (all Verified 2026-11-28)

| Area | Command |
|---|---|
| Rust format | `cargo fmt --all -- --check` |
| Rust lint | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Rust tests (no DB) | `cargo test --workspace` |
| Rust tests (incl. DB) | `docker compose up -d --wait && scripts/db/provision.sh && cargo test --workspace -- --include-ignored` (uses `netra_test`) |
| Web | `cd web && npm run typecheck && npm run lint && npm test && npm run build` |
| Extension | `cd extension && npm run typecheck && npm test && npm run build` |
| Compose file | `docker compose config --quiet` |

CI is not set up yet.

## 11. Troubleshooting

| Symptom | Fix |
|---|---|
| `cargo: command not found` | `~/.cargo/bin` is not on `PATH`; run `. "$HOME/.cargo/env"` (see §1) |
| Server: "refusing to start … is a superuser" | `DATABASE_URL` must use `netra_app`; run `scripts/db/provision.sh` and update `.env` |
| Server: "MIGRATOR_DATABASE_URL is required" | Add it, or set `NETRA_RUN_MIGRATIONS=false` and run `netra-server migrate` separately |
| Sign-in returns "Request origin is not allowed" | Open the web app at an origin listed in `NETRA_ALLOWED_ORIGINS` |
| DB tests panic "NETRA_TEST_DATABASE_URL must be set" | Add the test URLs to `.env` and run `scripts/db/provision.sh` |
| `docker compose up` fails with "Set NETRA_DB_PASSWORD" | Create `.env` from `.env.example` |
| Port 5433 already in use | Set a different `NETRA_DB_PORT` and update `DATABASE_URL` |
| `/health/ready` returns 503 | PostgreSQL is not running, or `DATABASE_URL` is wrong; check `docker compose ps` |
| Extension popup: "backend is not running" (formerly "Could not reach the NETRA API") | Nothing is listening on 8080; start `cargo run -p netra-server` and keep it running. Verify with `curl http://127.0.0.1:8080/health/ready` |
| Server exits with "invalid configuration" | The message lists every bad variable; fix them in `.env` |
