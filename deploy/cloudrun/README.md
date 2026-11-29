# NETRA on Google Cloud Run (prepared, NOT deployed)

Status: **Prepared locally (Proposed, D-048)**. Nothing in this folder has been run against Google Cloud. Every
step below creates billable resources or changes IAM, so **only the project owner runs it**, after approving the
project, region and cost. No other hosting provider is a substitute: the submitted URL must be a `*.run.app` URL.

## 1. Architecture (one public service with sidecars)

```mermaid
flowchart LR
  U[Browser / extension] -->|HTTPS *.run.app| W
  subgraph CR[Cloud Run service netra: one instance]
    W[web: Next.js standalone<br/>ingress :8080] -->|/netra-api → 127.0.0.1:8081| B[backend: netra-server<br/>127.0.0.1:8081]
    B -->|bearer token, loopback| M[bec-worker: NETRA-BEC 0.3.2 ONNX<br/>127.0.0.1:8788]
    B -->|bearer token, loopback| D[doc-worker: PaddleOCR<br/>127.0.0.1:8789]
  end
  B -->|Unix socket /cloudsql| SQL[(Cloud SQL PostgreSQL<br/>RLS, roles netra_migrator / netra_app)]
  M -.read-only gcsfuse.-> G[(Private GCS bucket<br/>model artefacts)]
  D -.read-only gcsfuse.-> G
  SM[Secret Manager] -.env secrets.-> B & M & D
  J[Cloud Run Job netra-migrate] -->|netra-server migrate| SQL
```

Why this shape:
- **Only the web container is public.** The backend and both workers bind `127.0.0.1` inside the instance, so they
  are unreachable from the internet and need no extra service-to-service auth layer (their bearer tokens still apply).
- **Same code as local development.** The browser already talks to the backend through the same-origin `/netra-api`
  proxy, so cookies, CSRF and the Origin allow-list work unchanged.
- **Modular monolith preserved** (ADR-0001): one backend binary; the two workers are the existing isolated processes.
- Trade-off: all four containers scale together, and a cold start loads both models. Splitting the workers into
  private services (ingress `internal`, ID-token auth) is the documented next step if load requires it.

Backend change required for this design (D-048, tested): plain `http://` worker URLs are accepted in production
**only for loopback**. Private-network addresses still require `https://`; public hosts are always refused.

## 2. Files

| File | Purpose |
|---|---|
| `backend.Dockerfile` | Rust release build → distroless `cc-debian12:nonroot`. Migrations embedded at compile time |
| `web.Dockerfile` | Next.js `output: standalone` (`NETRA_WEB_STANDALONE=1`), non-root, listens on `$PORT` (8080) |
| `bec-worker.Dockerfile` | Node 24 + onnxruntime-node; model mounted, never baked in |
| `doc-worker.Dockerfile` | Python 3.12 + PaddleOCR 3.7; models staged from the mount and checksum-verified |
| `service.yaml` | Knative service: 4 containers, Cloud SQL, gcsfuse volume, Secret Manager env, probes |
| `migrate-job.yaml` | Cloud Run Job running `netra-server migrate` as `netra_migrator` |
| `models.manifest.json` | Pinned model versions, revisions, label schema and SHA-256 |
| `models/paddleocr.sha256` | Per-file SHA-256 of the 16 OCR model files |
| `render.sh` | Local placeholder substitution into `out/` (git-ignored). No cloud calls |
| `/.dockerignore` | Keeps `.env`, weights, datasets, caches and build output out of every image |

## 3. Model artefacts (private bucket, pinned, verified)

Weights never enter Git or the images. Upload from the development machine into a **private** bucket
(uniform bucket-level access, public access prevention enforced):

```text
gs://<MODEL_BUCKET>/netra-bec/0.3.2/{model.onnx, manifest.json, tokenizer.json, tokenizer_config.json, labels.json}
gs://<MODEL_BUCKET>/paddleocr/3.7.0/official_models/...   (the 16 files listed in models/paddleocr.sha256)
```

At startup:
- `bec-worker` refuses to load unless `manifest.onnx_sha256` equals `NETRA_BEC_EXPECTED_SHA256` (pinned in
  `service.yaml`) **and** the ONNX file hashes to it (`model.mjs`, test `pinning.test.mjs`).
- `doc-worker` copies only the listed files to its in-memory cache and verifies every SHA-256 before serving
  (`netra_doc/models_check.py`, tests `ModelIntegrity`). Tampered, missing or path-traversal entries are refused.
- The runtime service account gets `roles/storage.objectViewer` **on that bucket only**.

## 4. Owner-run deployment steps (each needs explicit approval; all incur cost)

Replace `<...>`. Suggested region: `asia-south1` (Mumbai). Never reuse the development `.env` keys.

1. **Project and APIs**: `gcloud config set project <PROJECT_ID>`; enable `run`, `sqladmin`, `artifactregistry`,
   `secretmanager`, `storage`, `cloudbuild` APIs.
2. **Service accounts** (least privilege): `netra-run` (runtime) and `netra-migrate` (job). Grant
   `roles/cloudsql.client` to both, `roles/secretmanager.secretAccessor` per secret (only the secrets each needs),
   and `roles/storage.objectViewer` on the model bucket to `netra-run` only.
3. **Cloud SQL for PostgreSQL** (smallest suitable tier; private by default). Create database `netra`. Then, as the
   `postgres` user (e.g. Cloud SQL Studio or psql through the Cloud SQL Auth Proxy), run
   `deploy/postgres/provision-roles.sql` and `provision-database.sql` with fresh passwords. **Do not create
   `netra_app` with `gcloud sql users create`**: such users join `cloudsqlsuperuser`, and the server refuses to start
   with a privileged runtime role. Verify: `netra_app` must have no superuser, BYPASSRLS or role memberships.
4. **Secrets** (Secret Manager), generated fresh on a trusted machine, never printed or committed:
   `netra-database-url` (`postgres://netra_app:<pw>@localhost/netra?host=/cloudsql/<PROJECT>:<REGION>:<INSTANCE>`),
   `netra-migrator-database-url` (same for `netra_migrator`), `netra-field-encryption-keys` (`1:<openssl rand -hex 32>`),
   `netra-fingerprint-key` (`openssl rand -hex 32`, different), `netra-bec-worker-token`, `netra-doc-worker-token`
   (`openssl rand -hex 32` each). Losing the encryption key makes stored payment details unreadable: keep a backup
   version in Secret Manager.
5. **Model bucket**: create the private bucket, upload the files in §3, then run
   `gcloud storage hash` (or `sha256sum` locally) and compare with `models.manifest.json`.
6. **Images** (Artifact Registry repo `netra`, built for `linux/amd64`, e.g. with Cloud Build):
   `docker build --platform linux/amd64 -f deploy/cloudrun/<name>.Dockerfile -t <REGION>-docker.pkg.dev/<PROJECT>/netra/netra-<name>:<TAG> .`
   for `backend`, `web`, `bec-worker`, `doc-worker`; push.
7. **Render and migrate**: run `render.sh` (first deploy: use a temporary `PUBLIC_ORIGIN`, then re-render with the
   real `https://<service>-<hash>.<region>.run.app` origin), then
   `gcloud run jobs replace deploy/cloudrun/out/migrate-job.yaml && gcloud run jobs execute <SERVICE>-migrate --wait`.
8. **Deploy**: `gcloud run services replace deploy/cloudrun/out/service.yaml`, then allow public access to the web
   ingress only: `gcloud run services add-iam-policy-binding <SERVICE> --member=allUsers --role=roles/run.invoker`.
9. **Re-render with the real origin** (`NETRA_ALLOWED_ORIGINS` must be the exact `*.run.app` origin) and redeploy.

## 5. First-deployment verification (not yet done; required before sharing the URL)

| Check | How |
|---|---|
| Public URL serves the web app over HTTPS | open `https://<service>.run.app/login` |
| Backend reachable only through `/netra-api` | `curl https://…/netra-api/health/ready` → `database: up`; no other port is reachable |
| Cloud SQL socket visible to the backend sidecar | readiness above; if not, add an explicit `cloudsql` volume mount to the backend container |
| Workers ready, models verified | Cloud Logging: `model_ready` (bec) and `models_verified files=16` (doc); never content |
| Cold start, model load, peak memory | Cloud Monitoring per container; compare with §6 and adjust `service.yaml` limits |
| OCR and inference latency on Cloud Run CPUs | run the demo flow; expect slower than the M2 figures |
| Graceful shutdown | deploy a new revision; logs show `stopped` (doc) and a clean backend shutdown |
| No secrets or evidence in logs | Logs Explorer search for fixture account numbers and message text: 0 hits |
| Security headers | `curl -I` shows nosniff, DENY, CSP frame-ancestors, HSTS |

## 6. Local measurements used for the initial sizing (Apple M2, native arm64, NOT Cloud Run)

| Component | Measured | Initial limit |
|---|---|---|
| NETRA-BEC worker | model load incl. SHA-256 of the 1.1 GB ONNX: 2.0 s; RSS 1.94 GB after load, 2.15 GB after 20 requests; inference + explanation p50 331 ms, p95 384 ms (2 threads) | 2 vCPU, 3 GiB |
| Document worker | RSS 0.33 GB idle, 1.59 GB with en + Devanagari OCR loaded; native PDF 39 ms; OCR image 6.9–8.6 s (en), 11.7 s (en + hi), first request includes model load | 2 vCPU, 3 GiB |
| Backend | small (Rust); pool of 5 connections | 1 vCPU, 512 MiB |
| Web | Next.js standalone; JS bundle 797 KiB raw / 254 KiB gzip (all routes) | 1 vCPU, 1 GiB |

Cloud Run CPUs are x86 and usually slower per core than the M2, the model is read from gcsfuse rather than an SSD,
and `/tmp` counts against memory. Re-measure (§5) before trusting these numbers. Concurrency is deliberately low
(`containerConcurrency: 8`; the BEC queue holds 4, the doc worker runs one job at a time with a queue of 3).

## 7. Cost controls

`minScale: 0` (no idle instance cost, but cold starts load both models), `maxScale: 2`. Cloud SQL is billed while
running: stop the instance after judging if allowed. Set a billing budget alert before deploying.
