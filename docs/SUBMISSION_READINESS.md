# NETRA submission readiness

Status on 2026-11-29: **NOT READY to submit.** Three mandatory rules are unmet. The repository is private, nothing
is committed or pushed beyond the initial README, and there is no Cloud Run URL yet. All three need project-owner
actions (§M). Everything that can be prepared locally is prepared and tested.

**Official submission attempts: unchanged.** This work did not contact, test or automate the submission system.
Of the two attempts, none was used by this work.

Audit details: [HACKATHON_COMPLIANCE.md](HACKATHON_COMPLIANCE.md).

## A. Six-criterion matrix (summary)

| Criterion | Status | Key evidence |
|---|---|---|
| Code quality | Meets the bar | fmt, clippy `-D warnings`, tsc, ESLint, ruff `F` all clean; builds succeed |
| Security | Meets the bar for a prototype | 0 secrets in files and history; 0 known vulnerable dependencies; RLS and auth tests; new headers |
| Efficiency | Measured locally | model 2.0 s load / 2.15 GB; OCR 7–12 s per scanned page; BEC image cut to 393 MB |
| Testing | Strong | Rust 140 (82.0% lines), web 38, extension 21, ML 52, doc 18, BEC 11, E2E 40/40 + 16/16 + 47/47 |
| Accessibility | Automated WCAG 2.2 AA checks pass | axe: 0 violations on 20 page states; keyboard and 390 px checks |
| Problem alignment | Strong core flow | Alignment matrix: [HACKATHON_COMPLIANCE.md §3](HACKATHON_COMPLIANCE.md#3-problem-statement-alignment-matrix) |

## B. Mandatory submission restrictions

| Rule | Required | Current state | Status |
|---|---|---|---|
| Submission attempts | Max 2; the latest score counts | Unchanged; the owner controls submission | ✅ Respected |
| Repository visibility | Public | **Private**: anonymous `git ls-remote` returns "Repository not found"; the unauthenticated GitHub API returns 404 | ❌ Owner action |
| Branch count | Exactly one | Local `main` only; remote `origin/main` only (`origin/HEAD` is a pointer, not a branch) | ✅ |
| Repository size | Strictly < 10 MB | Publish set 5.61 MiB raw, **1.05 MiB packed** (§E) | ✅ (after the owner commits only this set) |
| Application URL | Official Cloud Run URL | None; deployment prepared, not run | ❌ Owner action |
| No other hosts | Not Vercel/Netlify/Render/Railway/localhost | Only Cloud Run is prepared | ✅ |
| Committed content | Source must be on GitHub | Remote has only the one-line README; all work is uncommitted | ❌ Owner action (commit + push when authorised) |

## C. Repository visibility

**Private (verified 2026-11-29)** by two read-only methods: anonymous clone access fails and the public API returns 404,
while authenticated `git ls-remote` works. The owner must make the repository public before submitting, and only
after reviewing §F.

## D. Branch count

Local: `main` (1). Remote: `origin/main` (1). No branch was created or deleted.

## E. Repository size measurements

| Measure | Value | Method |
|---|---|---|
| Current `.git` | 128 KiB | `du -sh .git` (1 commit, 3 objects) |
| Tracked files now | 1 (`README.md`) | `git ls-files` |
| Publish set (tracked + untracked, not ignored) | **408 files, 5.61 MiB raw** | `scripts/compliance/submission_check.py` |
| zlib-compressed (upper bound of Git objects) | 1.12 MiB | same script |
| **Packed Git size of the publish set** | **1.05 MiB** (`.git` 1.2 MiB) | throwaway repo in the scratchpad: `git add -A`, commit, `gc --aggressive` |
| Fresh clone size | Not measurable yet (nothing pushed) | would be about the packed size |
| Largest files | `ml/gold/drafts/nfmd-v2-drafts.jsonl` 698 KiB; `nfmd-gold-v1-drafts.jsonl` 453 KiB; `web/package-lock.json` 340 KiB; Laya result files 120–270 KiB | script top-15 list |
| Excluded local artefacts (kept on disk) | `ml/artifacts` 18 GB (incl. NETRA-BEC weights 1.1 GB), `ml/.hf-cache` 5.6 GB, `target` 6.8 GB, venvs 2.1 GB, `node_modules` ~1.3 GB, `ml/data` 231 MB, `.next` 221 MB, OCR models 27 MB | `.gitignore` (verified by `git status --ignored`) |

Gate: `python3 scripts/compliance/submission_check.py` fails above **8 MiB** raw, on any file over 1 MiB, on any
forbidden path (weights, datasets, caches, env files, keys, blind test data), on any secret pattern or local `.env`
value in files or history, and when there is not exactly one branch. It counts untracked files too, so nothing can
hide by being uncommitted. It was verified to fail on planted probe files (fake key, 1.2 MB `.onnx`).

## F. Public-release secret audit

| Check | Result |
|---|---|
| Working tree, all 408 publishable files: cloud keys, tokens, private keys, service-account JSON, DB URLs with passwords, NETRA key/token assignments | 0 hits |
| Exact-match search for each secret value in the local `.env` (9 values, never printed) | 0 hits |
| Full Git history (all refs, 1 commit) | 0 hits |
| Personal data | No real email domains (all `.example`/`.test`); the GitHub clone URL in `docs/DEVELOPMENT_SETUP.md` is the public repository path; no absolute home-directory paths |
| Financial records / evidence | Synthetic fixtures only; generated OCR fixtures and uploads are git-ignored |
| `.env.example` | Placeholders only |
| Blind test data | `ml/gold/blind/` publishes only README and template (not opened by this audit) |

**Outcome: READY for public release from a secrets standpoint.** No rotation is needed. The local `.env` and its
development keys were preserved and never displayed.

## G. Cloud Run readiness

Prepared: `deploy/cloudrun/` (four Dockerfiles, `service.yaml` with sidecars, migration job, pinned model manifest,
OCR checksums, render script, owner runbook), `.dockerignore`, backend loopback rule (D-048). Architecture, steps and
verification list: [deploy/cloudrun/README.md](../deploy/cloudrun/README.md).

| Item | Local validation |
|---|---|
| Backend image | Built (arm64, 65.6 MB distroless, non-root). Refuses to start without production config; started in production mode against the test DB; headers present; graceful shutdown; no secrets in logs |
| Web image | Built (arm64, 406 MB, non-root). Listens on the supplied `PORT`; headers present; 51 MB RSS |
| BEC worker image | Built (arm64, 393 MB). Real model mounted read-only: checksum verified, ready in 4 s, 1.46 GiB, p50 148 ms; refuses a non-pinned model |
| Doc worker image | Built for **linux/amd64** (546 MB; Paddle 3.3.1 has no Linux arm64 wheel). Models staged and verified (16 files); native PDF extraction OK. **OCR segfaulted under local x86 emulation**, whose CPU exposes no AVX; Paddle's x86 build needs it and Cloud Run CPUs provide it. **Unverified until run on real x86** (Cloud Build or Cloud Run) |
| Not measured | Cloud Run cold start, gcsfuse model read time, x86 latency, combined instance memory, concurrency under load |

## H. Deployment blockers

1. No Google Cloud access from this machine: `gcloud` is not installed and no project, account or billing was inspected.
2. Owner approval needed for project, region, budget, and every billable or IAM step (README §4).
3. OCR on real x86 is unverified (§G).
4. The public origin must be known to set `NETRA_ALLOWED_ORIGINS`, which takes two deploys or a custom domain.
5. Production secrets must be newly generated (never the development `.env`).

## I. Test evidence (actual results, this audit)

| Suite | Result |
|---|---|
| `cargo fmt --check` / `cargo clippy --workspace --all-targets -- -D warnings` | clean / clean |
| `cargo test --workspace -- --include-ignored` (real PostgreSQL) | **140 passed, 0 failed**: unit 78, auth 13, business 7, db_security 10, evidence 2, health 8, model 2, vendor_api 8, vendor_db_security 3, CLI 9 |
| Rust coverage (`cargo llvm-cov`) | lines **82.04%**, functions 80.35%, regions 78.93% |
| Web: Vitest / tsc / ESLint / `next build` | 38 passed / clean / clean / OK |
| Extension (Vitest) | 21 passed |
| ML offline (`unittest`) | 52 passed (coverage 31%: training scripts are not unit-tested) |
| Document worker | 18 passed (coverage 68%; OCR paths covered by the evidence E2E) |
| NETRA-BEC worker (real model) | 11 passed, 0 skipped; lines 94.8%, branches 79.6% |
| Browser E2E, real workers, test DB: Day 3 vendor demo | **40/40** |
| Browser E2E: evidence upload | **16/16** |
| Browser E2E: accessibility | **47/47** |
| Failed worker (live: BEC worker stopped) | Message check returns 503 problem with no model output; automated tests cover disabled, unreachable, malformed and timeout cases |
| Service logs after E2E | 0 content hits in backend, both worker and web logs |
| Dependency audits | cargo 0 vulns (1 unmaintained warning); npm 0 ×3; pip 0 ×2 |
| Secret scan + size gate | PASS |

## J. Accessibility findings

Tooling: axe-core 4.x (already in `web/node_modules`) driven by puppeteer-core in installed Chrome
(`web/e2e/a11y-e2e.mjs`). Pages: login, register (normal and error state), dashboard, workspace, vendor directory,
add-vendor form, vendor detail and all 8 tabs, approval inbox, message check (empty and with a real model result),
upload evidence: 20 states.

| Found (first run) | Fix | Now |
|---|---|---|
| Login/register had no `<main>` and no `<h1>` | `<main>` in the auth layout; `CardTitle as="h1"` | pass |
| Approvals and checks had no `<h1>` | page titles as `<h1>` | pass |
| Error alert text failed contrast (serious) | light-theme `--destructive` darkened to red-700 equivalent | pass |
| 26 px horizontal scroll at 390 px on Message check | tab row wraps | pass |
| Check results not announced | screen-reader status "Check complete…" | pass |
| Heading order skipped (h1 → h3) on result cards | result card titles are `<h2>` | pass |
| `aria-label` on a plain `div` | `role="group"` | pass |

Final: **0 violations, 0 items needing review**. Keyboard: every page tabbable, every focused control named with a
visible focus ring; login works keyboard-only. Not done: screen-reader testing with users, dark theme, Safari/Firefox,
zoom 200%/400% beyond the 390 px reflow check. No WCAG conformance claim is made beyond these automated and keyboard checks.

## K. Problem-statement alignment

See [HACKATHON_COMPLIANCE.md §3](HACKATHON_COMPLIANCE.md#3-problem-statement-alignment-matrix). In short:
- **Lead with:** Vendor Intelligence, Message check, Upload evidence, business-context outcome, three-person payment-change approval.
- **Show as supporting:** NETRA-BEC's advisory signals and explanation (own trained model), security.
- **Keep secondary (do not demo):** extension, CLI, Laya, NETRA-Vision, annotation tooling.
- **Not built:** graph, incident response.

## L. Remaining risks

R1 runtime AI is discriminative while the headline says "Generative AI"; R2 private repository; R3 no Cloud Run URL
and OCR unverified on x86; R4 breadth of `ml/` tooling; R5 synthetic data only, model Evaluated not Adopted; R6 a
two-person business cannot complete the three-person rule. Details: [HACKATHON_COMPLIANCE.md §5](HACKATHON_COMPLIANCE.md#5-remaining-risks).

## M. Manual actions for the project owner (in order)

1. **Review** this document, `HACKATHON_COMPLIANCE.md` and `git status`, and decide what to commit (all 408 files pass the gate).
2. **Authorise a commit and push to `main`** (Claude will not do it without an explicit instruction), then re-run `python3 scripts/compliance/submission_check.py`.
3. **Make the repository public** on GitHub (Settings → General → Danger Zone). Keep exactly one branch.
4. **Choose a Google Cloud project, region (suggested `asia-south1`) and budget**, install `gcloud`, set a billing alert.
5. **Run the Cloud Run runbook** (`deploy/cloudrun/README.md` §4), creating fresh production secrets; then run the §5 first-deployment checks (including OCR on x86) and re-measure memory and latency.
6. Decide R1 (optional, small generative step under OD-01) **before** the first submission, or present without it.
7. Run the internal release checklist below, then submit **once**.

## Internal release checklist (before attempt 1)

- [ ] `submission_check.py` PASS on the pushed commit; GitHub shows one branch; repository public and under 10 MB
- [ ] Fresh clone builds: `cargo build`, `npm ci && npm run build` (web), worker tests
- [ ] All suites in §I green on the final commit
- [ ] Cloud Run URL loads `/login` over HTTPS; `/netra-api/health/ready` reports the database up
- [ ] Both workers ready on Cloud Run (`model_ready`, `models_verified files=16`); a scanned invoice is OCR'd on Cloud Run
- [ ] Demo walkthrough (below) done on the Cloud Run URL with test fixtures, timed, logs checked for content (0 hits)
- [ ] README links to the Cloud Run URL and states limitations honestly

## Deployment readiness checklist

- [ ] Project, region, budget approved · [ ] APIs enabled · [ ] service accounts least-privilege
- [ ] Cloud SQL created; roles via SQL; `netra_app` verified unprivileged · [ ] migration job succeeded
- [ ] Secrets created fresh (6) · [ ] model bucket private, files uploaded, checksums compared
- [ ] Images built for linux/amd64 and pushed · [ ] service deployed; only `web` public
- [ ] `NETRA_ALLOWED_ORIGINS` = exact `*.run.app` origin · [ ] §5 verification table complete

## Final demo checklist

- [ ] Test business and four test users exist (owner, admin, finance operator, approver/auditor); every name marked TEST FIXTURE
- [ ] Vendor "Acme Steel (test fixture)" with verified domain, verified phone contact, approved bank account, ≥ 1 payment record
- [ ] Spoof email text and the synthetic invoice image ready
- [ ] Workers warm (first OCR includes model load) · [ ] presenter knows the limitations list

## N. Final demo story

**The problem (30 s).** An accounts-payable executive at a small Indian manufacturer receives an email: "Our bank
account has changed due to an audit. Please pay today's invoice to the new account." It comes from
`acmesteel-payments.example`, one word away from the real supplier. There is no malicious link or attachment, so
generic phishing filters see a polite business email. Indian MSMEs lose money exactly this way.

**Why generic detection is not enough (20 s).** Whether this message is dangerous depends on facts only the business
knows: the supplier's real domain, its approved bank account, who confirmed it and when. NETRA compares every message
and invoice with those verified records.

**Live flow (4 min, test fixtures only):**
1. **Vendor Intelligence**: the supplier's verified domain, verified contact and approved bank account (masked; stored encrypted).
2. **Message check**: paste the spoof email. NETRA-BEC, our own fine-tuned model running locally, flags a bank-detail-change intent with urgency and explains which sentences drove it (advisory). The business-context rules give the outcome: **Requires verification. The payment instructions differ from the vendor's approved method, and the sender could not be matched to the verified supplier.**
3. **Upload evidence**: the matching invoice image goes through local OCR. The new account appears masked, flagged "confirm manually", and compared with the approved one.
4. **Safe process**: an admin opens a payment-change request; the old account stays active. The admin tries to approve their own request and NETRA refuses. The approver calls the supplier on the previously verified number and the vendor reads back the account. The owner approves, the new account becomes active, and the old one moves to history.
5. **Re-check**: the same details from the genuine domain now show "no discrepancy found", while the spoofed sender is still flagged.

**What the demo proves.** The end-to-end prevention workflow runs on real code: the trained model, local OCR,
encrypted versioned records, enforced separation of duties, and explainable outcomes. Automated browser tests
(40/40) back it up.

**Limitations to state.** The model is trained and evaluated on synthetic data and is advisory (not Adopted). NETRA
does not verify bank-account ownership, move money or block transfers. Evidence is not yet stored, and payment review
and incident response are next. The runtime AI is a classifier and OCR, not generative AI.

## Recommended submission strategy

- **Attempt 1:** only after §M items 1–5 and the internal release checklist are complete on the Cloud Run URL.
- **Attempt 2:** only for a significant, independently tested improvement (for example evidence persistence plus
  payment review, or a verified fix after attempt 1). Because the latest score counts, never resubmit a change that is
  not fully re-tested.
- Never use the submission platform for testing.

## Next feature milestone (after compliance)

Day 4 as planned in CONTEXT.md §11: persist evidence and assessments, then payment review on the D-046 workflow.
Before that, if the owner chooses (R1), one narrowly scoped generative step with no authority over outcomes.
