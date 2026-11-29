# Database Schema

> **Status:** Approved logical design. **Implemented migrations:** `20261128000001_baseline.sql` (citext) and
> `20261128000002_identity_tenancy.sql` (users, businesses, business_memberships, auth_sessions, invitations,
> audit_logs, RLS, grants). Those tables are documented **as built** in §2, §4.1 and §4.7. All other tables are still
> the target design. This document is the target schema;
> when migrations are written, this file must be updated in the same task to match them exactly.
> Column lists are the intended baseline and will be refined during implementation.

## 1. Conventions

| Topic | Convention |
|---|---|
| Naming | Tables plural `snake_case`; columns `snake_case`; FKs `<entity>_id`; enums as `TEXT` + `CHECK` (or PG enums — decide in Phase 1) |
| Primary keys | `id uuid PRIMARY KEY DEFAULT uuidv7()` (PostgreSQL 18 built-in UUIDv7). The app generates the ID only when it must set tenant context first (new businesses use `Uuid::now_v7()`) |
| Tenancy | Every business-owned table has `business_id UUID NOT NULL REFERENCES businesses(id)` |
| Timestamps | `created_at timestamptz NOT NULL DEFAULT now()`; `updated_at` where rows are mutable |
| Money | `amount_minor BIGINT NOT NULL` + `currency CHAR(3) NOT NULL DEFAULT 'INR'`, `CHECK (amount_minor >= 0)` |
| Soft delete | `archived_at timestamptz` for user-facing records; financial/evidence/audit records are never hard-deleted by the app |
| JSONB | Only for genuinely variable/structured payloads (model output, settings, metadata). Validate before insert |
| Sensitive data | Bank account numbers: `BYTEA` ciphertext + `BYTEA` keyed fingerprint + `last4` (P-003) |
| Immutability | Payment method details, extraction outputs, risk assessments, audit logs are append-only (enforced by grants/triggers) |
| Indexes | Index every FK; composite indexes lead with `business_id` |
| Migrations | SQLx migrations in `migrations/`, forward-only, reviewed, never edited after being applied to a shared environment |

## 2. Database roles and Row-Level Security

**Implemented Day 2 (D-024, D-025).**

### 2.1 Roles

| Role | Used by | Attributes | Privileges |
|---|---|---|---|
| `netra` (container superuser) | `scripts/db/provision.sh` only, via the container's local socket | SUPERUSER | Creates roles and the test database, applies database/schema grants |
| `netra_migrator` | `MIGRATOR_DATABASE_URL`: migrations at startup (`NETRA_RUN_MIGRATIONS=true`) or `netra-server migrate` | LOGIN, NOSUPERUSER, NOBYPASSRLS, NOCREATEDB, NOCREATEROLE | Owns every table, function and `_sqlx_migrations`; `CREATE` on schema `public` and on the database (for trusted extensions) |
| `netra_app` | `DATABASE_URL`: the running backend | LOGIN, NOSUPERUSER, **NOBYPASSRLS**, NOCREATEDB, NOCREATEROLE, NOINHERIT, member of no role | `USAGE` on `public` (no `CREATE`); per-table grants from migrations; **no DELETE/TRUNCATE anywhere**; no access to `_sqlx_migrations` |

`PUBLIC` loses `CONNECT`/`TEMPORARY` on the databases and `CREATE` on `public`, and the migrator's functions are
not executable by `PUBLIC` by default. On startup the server checks its own role. It **refuses to start** if the
role is a superuser, has BYPASSRLS or CREATEROLE, or owns tables (`db::runtime_role_safety`). No sequences are used
(UUID keys), so no sequence privileges are needed.

**Runtime grants (`netra_app`):**

| Table | SELECT | INSERT | UPDATE (columns) | DELETE |
|---|:-:|:-:|---|:-:|
| `users` | ✔ | ✔ | name, password_hash, account_status, email_verified_at, last_login_at | — |
| `auth_sessions` | ✔ | ✔ | revoked_at, last_used_at | — |
| `businesses` | ✔ | ✔ | business_name, business_type, business_metadata | — |
| `business_memberships` | ✔ | ✔ | role, status | — |
| `invitations` | ✔ | ✔ | status, accepted_by, accepted_at | — |
| `audit_logs` | ✔ | ✔ | — (append-only) | — |

### 2.2 Tenant context

```sql
-- Inside the request transaction, AFTER the backend has authenticated the user
-- and verified their active membership and role (businesses::access::authorize):
SELECT set_config('app.current_user_id', '<user uuid>', true),
       set_config('app.current_business_id', '<business uuid>', true);
```

- `true` makes the settings **transaction-local**. They disappear at COMMIT or ROLLBACK (and SQLx rolls back a
  dropped transaction), so pooled connections cannot carry context between requests. This is tested.
- The helper functions `netra_current_business_id()` and `netra_current_user_id()` return NULL when a setting is
  unset or empty, and the policies then match nothing (**fail closed**).
- These settings do **not** authenticate anything. They only bind queries to the context the backend already
  authorised.

### 2.3 Policies (all tenant tables: `ENABLE` + `FORCE ROW LEVEL SECURITY`)

FORCE makes policies bind the table owner (`netra_migrator`) too. This is tested.

| Table | SELECT | INSERT (WITH CHECK) | UPDATE (USING / WITH CHECK) |
|---|---|---|---|
| `businesses` | with business context: `id = ctx`; otherwise businesses where the current user has an active membership | `id = ctx AND created_by = current user` | `id = ctx` / `id = ctx` |
| `business_memberships` | with business context: `business_id = ctx`; otherwise `user_id = current user` | `business_id = ctx` | `business_id = ctx` / `business_id = ctx` |
| `invitations` | with business context: `business_id = ctx`; otherwise only the row whose `token_hash` equals `app.invitation_token_hash` (set from a token the user presented) | `business_id = ctx` | `business_id = ctx` / `business_id = ctx` |
| `audit_logs` | with business context: `business_id = ctx`; otherwise the current user's own platform events (`business_id IS NULL AND actor_user_id = current user`) | `business_id IS NULL OR business_id = ctx` | no UPDATE grant |

No DELETE policies exist (and there are no DELETE grants).

**Not RLS-protected (by design):** `users` and `auth_sessions` are global identity tables. Login must find a user
by email and a session by token hash *before* any user or tenant context exists. They are protected by column-level
grants (email and IDs cannot be updated, nothing can be deleted) and by the `auth` module being their only reader.
They contain no business data.

### 2.4 Rules for future tenant tables

Every new business-owned table must have: `business_id uuid NOT NULL REFERENCES businesses(id)`; ENABLE + FORCE RLS
with policies keyed on `netra_current_business_id()`; explicit minimal `GRANT`s to `netra_app` (no blanket
defaults); cross-tenant SELECT/UPDATE/INSERT tests in `crates/netra-server/tests/db_security.rs`; and access only
through `tenancy::begin_for_user` + `businesses::authorize`.

## 3. Entity-relationship overview

```mermaid
erDiagram
    users ||--o{ business_memberships : has
    businesses ||--o{ business_memberships : has
    businesses ||--o{ invitations : issues
    users ||--o{ auth_sessions : owns
    users ||--o{ mfa_credentials : owns
    users ||--o{ api_tokens : owns

    businesses ||--o{ vendors : owns
    vendors ||--o{ vendor_identifiers : has
    vendors ||--o{ vendor_payment_methods : has
    vendors ||--o{ vendor_change_requests : has
    vendor_change_requests ||--o{ vendor_verifications : receives
    vendor_change_requests }o--o| vendor_payment_methods : proposes

    businesses ||--o{ evidence_files : owns
    evidence_files ||--o{ evidence_extractions : produces
    evidence_extractions ||--o{ extracted_entities : yields
    extracted_entities ||--o{ evidence_entity_links : resolves
    threat_entities ||--o{ evidence_entity_links : referenced_by
    threat_entities ||--o{ threat_relationships : source_or_target

    vendors ||--o{ invoices : bills
    invoices ||--o{ transactions : paid_by
    transactions ||--o{ payment_approvals : reviewed_by
    transactions ||--o{ payment_risk_checks : checked_by
    risk_assessments ||--o{ risk_factors : contains

    businesses ||--o{ incidents : owns
    incidents ||--o{ incident_events : timeline
    incidents ||--o{ incident_evidence : links
    incidents ||--o{ incident_entities : links
    incidents ||--o{ incident_reports : generates
    businesses ||--o{ audit_logs : records
```

## 4. Tables

Legend: **PK** primary key · **FK** foreign key · **T** tenant-owned (has `business_id` + RLS) · **G** global.

### 4.1 Identity and tenancy (**implemented**, migration `20261128000002`)

#### `users` (G, no RLS)
| Column | Type | Constraints / notes |
|---|---|---|
| id | uuid PK | `DEFAULT uuidv7()` |
| name | text NOT NULL | trimmed length 1–100 |
| email | citext NOT NULL | `UNIQUE` (case-insensitive); CHECK lowercase, trimmed, 3–254 chars, contains `@` |
| password_hash | text NOT NULL | CHECK starts with `$argon2id$` (PHC string). Never returned by the API |
| account_status | text NOT NULL DEFAULT 'active' | `active` \| `locked` \| `disabled` |
| email_verified_at | timestamptz NULL | Email verification not implemented yet (deferred) |
| last_login_at | timestamptz NULL | |
| created_at, updated_at | timestamptz NOT NULL | `updated_at` maintained by trigger |

#### `businesses` (T, RLS)
| Column | Type | Constraints / notes |
|---|---|---|
| id | uuid PK | the tenant ID |
| business_name | text NOT NULL | trimmed length 2–200 |
| business_type | text NOT NULL DEFAULT 'other' | `sole_proprietorship`, `partnership`, `llp`, `private_limited`, `public_limited`, `other` |
| business_metadata | jsonb NOT NULL DEFAULT '{}' | must be a JSON object (no API writes it yet) |
| created_by | uuid NOT NULL FK users | |
| created_at, updated_at | timestamptz | trigger-maintained `updated_at` |

Replaces the earlier draft columns (`legal_name`, `display_name`, `gstin`, `settings`), which are not implemented.

#### `business_memberships` (T, RLS)
`id`, `business_id` FK, `user_id` FK, `role` (`owner`, `admin`, `finance_operator`, `approver_auditor`), `status`
(`active`, `suspended`, `removed`; default `active`), `created_at`, `updated_at`.
`UNIQUE (business_id, user_id)`; partial index on `user_id WHERE status = 'active'`. A user may belong to many
businesses; a business has many members. Not yet enforced in the DB: "at least one active owner" (no API can
remove or demote members yet).

#### `auth_sessions` (G, no RLS)
`id`, `user_id` FK, `session_token_hash bytea UNIQUE` (exactly 32 bytes = SHA-256), `expires_at` (CHECK > created_at),
`revoked_at`, `created_at`, `last_used_at`, `ip_address inet`, `user_agent` (≤ 512 chars).
Partial index on `user_id WHERE revoked_at IS NULL`. The raw token is never stored. CSRF tokens are derived, not
stored, so there is no `csrf_secret_hash` column.

#### `invitations` (T, RLS)
`id`, `business_id` FK, `email citext` (normalised), `role` (`admin`, `finance_operator`, `approver_auditor`;
**`owner` is not allowed**), `token_hash bytea UNIQUE` (32 bytes), `status` (`pending`, `accepted`, `revoked`),
`invited_by` FK, `expires_at` (7 days), `accepted_by`, `accepted_at`, `created_at`.
Partial unique index: one `pending` invitation per `(business_id, email)`. CHECK: `accepted` ⇔ `accepted_by` and
`accepted_at` set. Expiry is evaluated at read time (`expires_at > now()`), so there is no `expired` status.

#### Not yet implemented from the original inventory
`email_verification_tokens`, `mfa_credentials`, `mfa_recovery_codes`, `api_tokens`. Their designs below remain the
target. Email verification and MFA are deferred.

#### `email_verification_tokens` (G) — *planned*
`id`, `user_id`, `token_hash bytea UNIQUE`, `purpose` (`verify_email`, `password_reset`), `expires_at`, `used_at`, `created_at`.

#### `mfa_credentials` (G) — *planned*
`id`, `user_id`, `kind` (`totp`), `secret_ciphertext bytea` (encrypted), `confirmed_at`, `last_used_step bigint` (replay prevention), `created_at`, `revoked_at`.

#### `mfa_recovery_codes` (G) — *planned*
`id`, `user_id`, `code_hash text` (Argon2id), `used_at`, `created_at`.

#### `api_tokens` (G, scoped to a business via column) — *planned*
`id`, `user_id`, `business_id` (FK, token valid for one business), `name`, `prefix text` (displayable, e.g. `netra_pat_ab12`), `token_hash bytea UNIQUE`, `scopes text[]`, `last_used_at`, `expires_at`, `revoked_at`, `created_at`.

### 4.2 Vendor Intelligence (Module 1) (**implemented**, migration `20261129000003_vendor_intelligence`)

Seven tenant tables, all owned by `netra_migrator`, with RLS **enabled and forced** (`business_id = netra_current_business_id()`
for SELECT/INSERT/UPDATE, so missing context matches nothing). `netra_app` gets SELECT + INSERT and **column-restricted** UPDATE,
with **no DELETE**. Every child table references its vendor through a **composite FK `(business_id, vendor_id) → vendors(business_id, id)`**,
so a row can never point at another tenant's vendor, even if application code is wrong (tested: SQLSTATE 23503). The design follows
D-045 (encryption) and D-046 (maker-checker). It replaces the earlier `vendor_identifiers` / `vendor_change_requests` / `vendor_verifications`
sketch: contacts and domains are separate tables, and attestations go to an append-only event table.

```mermaid
erDiagram
  vendors ||--o{ vendor_contacts : has
  vendors ||--o{ vendor_domains : has
  vendors ||--o{ vendor_payment_methods : "versions (lineage)"
  vendor_payment_methods ||--o| vendor_payment_methods : supersedes
  vendors ||--o{ vendor_payment_change_requests : has
  vendor_payment_change_requests ||--|| vendor_payment_methods : proposes
  vendor_payment_change_requests }o--o| vendor_payment_methods : replaces
  vendor_payment_change_requests }o--o| vendor_contacts : "verified via"
  vendors ||--o{ vendor_verification_events : "attestations (append-only)"
  vendors ||--o{ vendor_payment_records : "payment history"
  vendor_payment_records }o--o| vendor_payment_methods : "paid to"
```

#### `vendors`
`id`, `business_id`, `legal_name`, `legal_name_key` (normalised, for duplicate *warnings* only), `display_name`, `vendor_code` (unique per
business), `gstin` (format + checksum; unique per business), `gstin_status` (`format_validated` | `internally_verified`; there is **no**
"officially verified" value because no external integration exists), `contact_email`, `contact_phone`, `address`, `notes`,
`status` (`active` | `inactive` | `suspended`), `status_reason`, `onboarding_status` (`pending` | `completed`), `onboarded_by/at`
(CHECK `onboarded_by <> created_by`), `created_by/at`, `updated_at`, `row_version` (optimistic concurrency).

#### `vendor_contacts` / `vendor_domains`
One row per email or phone (contacts), or per exact ASCII/punycode domain (`domain`, `domain_unicode`, `allow_subdomains`).
- `verification_status`: `unverified`, `pending_verification`, `verified`, `rejected`, `expired`, `revoked`. A `verified` row whose
  `review_due_at` has passed **reads as `expired`**.
- Also: `verification_method`, `verified_by/at` (CHECK verifier ≠ creator), `notes`.
- Unique `(business_id, vendor_id, kind|domain, normalized_value)`.
- Public webmail domains and registry suffixes are refused by the application.

#### `vendor_payment_methods` (versioned; details immutable)
- **Identity and lifecycle:** `id`, `lineage_id`, `version` (never reused), `supersedes_id`, `method_type` (`bank_account` | `upi`),
  `purpose`, `is_primary`, `status` (`pending_verification` → `active` | `rejected` | `cancelled`; `active` → `superseded` | `revoked`).
- **Display fields:** `beneficiary_name`, `bank_name`, `ifsc`.
- **Protected secret (D-045):** `secret_ciphertext` (AES-256-GCM ciphertext + tag), `secret_nonce` (12 bytes), `secret_key_version`,
  `secret_fingerprint` (HMAC-SHA-256, 32 bytes), `fingerprint_key_version`.
- **Masked and comparison helpers:** `display_masked`, `account_last4`, `account_length`, `upi_handle`.
- **Provenance:** `source` (`change_request`), `evidence_sha256`, `created_by`, `verified_by/at`, `approved_by/at`, `effective_at`,
  `superseded_at`, `status_changed_at`, `status_reason`.
- **Database-enforced rules:**
  - trigger `netra_vpm_guard` rejects any change to detail columns and any illegal transition (SQLSTATE P0001), even for the owner;
  - column grants allow only lifecycle columns to be updated;
  - CHECK: `active`/`superseded` require a verifier, an approver and `effective_at`;
  - CHECK: approver ≠ creator and ≠ verifier;
  - partial unique indexes: one active **primary** per `(vendor, purpose)`, one active row per fingerprint per vendor, and one live
    successor per version.

#### `vendor_payment_change_requests` (maker-checker)
- **Content:** `change_type` (`add_payment_method` | `replace_payment_method`), `proposed_payment_method_id` (unique),
  `previous_payment_method_id` (required for replace), `reason`, `request_channel`, `evidence_sha256`, `evidence_note`,
  `requested_by/at`, `expires_at` (14 days).
- **Verification:** `verified_by/at`, `verification_method` (`callback_known_number`, `verified_email_thread`, `in_person`,
  `video_call`), `verification_contact_id`, `verification_notes`, `details_confirmed`.
- **Decision:** `decided_by/at`, `decision_reason`, `row_version`.
- **Statuses:**

```mermaid
stateDiagram-v2
  [*] --> verification_pending: requested (ManageVendors)
  verification_pending --> awaiting_approval: verified (VerifyVendorChanges, ≠ requester, trusted contact, read-back matches)
  awaiting_approval --> approved: approved (VerifyVendorChanges, ≠ requester, ≠ verifier) / new version active, old superseded
  verification_pending --> rejected: rejected (≠ requester, reason)
  awaiting_approval --> rejected
  verification_pending --> cancelled: cancelled (requester)
  awaiting_approval --> cancelled
  verification_pending --> expired: past expires_at
  awaiting_approval --> expired
```

- **Enforced by:**
  - trigger `netra_vpcr_guard`: content is immutable, transitions are legal, and a recorded verification cannot be changed;
  - CHECKs: three different people; `awaiting_approval`/`approved` need a verification; `rejected` needs a reason;
  - partial unique index: one open request per vendor.

#### `vendor_verification_events` (append-only)
`subject_type` (`vendor`, `contact`, `domain`, `payment_method`, `payment_change_request`, `payment_record`), `subject_id`, `action`
(`verified`, `revoked`, `requested`, `confirmation_mismatch`, `approved`, …), `method`, `trusted_contact_id`, `evidence_sha256`, `notes`,
`actor_id`, `created_at`. `netra_app` has SELECT + INSERT only.

#### `vendor_payment_records` (payment history; user-entered, not bank-confirmed)
- **Record:** `amount_minor` (bigint paise), `currency`, `paid_on`, `invoice_reference` + `invoice_reference_normalized` (indexed for
  duplicate detection; deliberately **not** unique), `payment_method_id`, `transaction_reference_masked` (last 4 only),
  `payment_status`.
- **Provenance:** `source` (`user_entered` | `imported`; only `user_entered` is produced today), `verification_status` (`unverified` |
  `verified`, verifier ≠ creator), `record_status` (`current` → `corrected` | `voided`), `corrects_id` (one correction per record),
  `correction_reason`, `evidence_sha256`, `notes`.
- **Immutability:** trigger `netra_vpr_guard` makes details immutable; a correction is a new row.

### 4.3 Financial data (Module 6)

#### `invoices` (T)
`id`, `business_id`, `vendor_id NULL`, `invoice_number`, `invoice_number_normalized`, `invoice_date date`, `due_date date NULL`, `amount_minor bigint`, `currency`, `status` (`recorded`, `under_review`, `approved`, `rejected`, `paid_externally`, `cancelled`), `source_evidence_id NULL`, `created_by`, `created_at`, `updated_at`.
Index `(business_id, vendor_id, invoice_number_normalized)` — used by duplicate-invoice rule (not unique: duplicates must be recordable to be detected).

#### `transactions` (T) — payment instructions under review; NETRA does not execute them
`id`, `business_id`, `vendor_id NULL`, `invoice_id NULL`, `amount_minor`, `currency`, `beneficiary_type` (`bank_account`, `upi`), `beneficiary_fingerprint bytea`, `beneficiary_display` (masked), `beneficiary_ifsc NULL`, `matched_payment_method_id NULL FK`, `status` (`draft`, `pending_review`, `approved`, `rejected`, `paid_externally`, `cancelled`), `external_reference NULL`, `paid_at NULL` (user-recorded), `created_by`, `created_at`, `updated_at`.

#### `payment_risk_checks` (T)
`id`, `business_id`, `transaction_id FK`, `risk_assessment_id FK`, `created_at`.

#### `payment_approvals` (T)
`id`, `business_id`, `transaction_id FK`, `approver_id FK users`, `decision` (`approve`, `reject`), `reason text NOT NULL`, `created_at`. `UNIQUE (transaction_id, approver_id)`; approver ≠ creator.

#### `approval_policies` (T) — *added during design (P1)*
`id`, `business_id`, `subject` (`vendor_payment_change`, `transaction`), `min_amount_minor NULL`, `required_approvals smallint CHECK (1..3)`, `enabled`, `created_by`, `created_at`, `updated_at`.

### 4.4 Evidence (Modules 2–3)

#### `evidence_files` (T)
| Column | Type | Notes |
|---|---|---|
| id | uuid PK | |
| business_id | uuid | |
| uploader_id | uuid FK users | |
| kind | text | `email_text`, `eml`, `message_text`, `pdf`, `image`, `url`, `qr_image`, `audio` |
| source_channel | text | `web`, `extension`, `cli`, `api` |
| original_filename | text NULL | display only; never used as storage path |
| declared_mime | text NULL | client-supplied |
| detected_mime | text NOT NULL | server-detected |
| size_bytes | bigint NOT NULL | |
| sha256 | bytea NOT NULL | 32 bytes |
| storage_key | text NOT NULL | `{business_id}/{evidence_id}` — opaque |
| submitted_url | text NULL | for `kind = url` |
| scan_status | text | `pending`, `clean`, `infected`, `error` |
| processing_status | text | `received`, `scanning`, `queued`, `processing`, `processed`, `failed`, `quarantined` |
| processing_error | text NULL | sanitised code, no raw content |
| uploaded_at | timestamptz | |
| processed_at | timestamptz NULL | |
Index: `(business_id, sha256)` (duplicate detection), `(business_id, uploaded_at DESC)`.

#### `processing_jobs` (T) — *added during design, mechanism per OD-03*
`id`, `business_id`, `job_type` (`scan`, `extract`, `assess`, `report`), `subject_id`, `status` (`queued`, `running`, `succeeded`, `failed`, `dead`), `attempts`, `max_attempts`, `run_after`, `locked_by`, `locked_at`, `last_error`, `created_at`, `updated_at`.

#### `evidence_extractions` (T) — append-only
`id`, `business_id`, `evidence_file_id FK`, `extractor` (`eml_parser`, `pdf_text`, `ocr`, `qr`, `url_fetch`, `llm`, `stt`), `provider NULL`, `model NULL`, `model_version NULL`, `prompt_version NULL`, `schema_version text NOT NULL`, `status` (`succeeded`, `failed`, `invalid_output`), `output jsonb` (schema-validated), `overall_confidence numeric(4,3) NULL CHECK 0..1`, `started_at`, `completed_at`, `error_code NULL`.

#### `extracted_entities` (T)
`id`, `business_id`, `extraction_id FK`, `evidence_file_id FK`, `entity_type` (see data dictionary), `raw_value` (sensitive types stored masked/encrypted), `normalized_value NULL`, `value_fingerprint bytea NULL`, `confidence numeric(4,3)`, `locator jsonb` (`{"header":"From"}`, `{"page":1,"bbox":[...]}`, `{"start":120,"end":134}`), `created_at`.

#### `evidence_entity_links` (T)
`id`, `business_id`, `extracted_entity_id FK`, `threat_entity_id FK`, `role` (`sender`, `reply_to`, `recipient`, `beneficiary`, `mentioned`, `payee`), `created_at`. `UNIQUE (extracted_entity_id, threat_entity_id, role)`.

### 4.5 Risk and threat intelligence (Modules 4–5)

#### `threat_entities` (T)
`id`, `business_id`, `entity_type` (`vendor`, `email_address`, `domain`, `url`, `phone`, `upi_id`, `bank_account`, `invoice`, `transaction`, `evidence`, `incident`), `normalized_value NULL` (NULL for sensitive types), `value_fingerprint bytea NULL`, `display_value` (masked for sensitive), `ref_id uuid NULL` (points to vendor/invoice/etc. row for internal entity types), `trust_status` (`verified_record`, `user_reported`, `external_indicator`, `ai_inferred`, `unknown`), `first_seen_at`, `last_seen_at`.
Unique: `(business_id, entity_type, coalesce(normalized_value, encode(value_fingerprint,'hex')))`.

#### `threat_relationships` (T)
`id`, `business_id`, `source_entity_id FK`, `target_entity_id FK`, `relationship_type` (`appears_in`, `sent_by`, `associated_with`, `requests_payment_to`, `impersonates`, `connected_to`, `previously_reported_with`), `provenance` (`verified_record`, `user_report`, `external_indicator`, `ai_inferred`, `rule_inferred`), `evidence_file_id NULL`, `extraction_id NULL`, `risk_factor_id NULL`, `confidence numeric(4,3) NULL`, `explanation text`, `created_by NULL`, `created_at`.
Index `(business_id, source_entity_id)`, `(business_id, target_entity_id)`.

#### `risk_assessments` (T) — immutable
| Column | Type | Notes |
|---|---|---|
| id | uuid PK | |
| business_id | uuid | |
| subject_type | text | `evidence`, `transaction`, `vendor_change_request`, `invoice` |
| subject_id | uuid | |
| classification | text | `low`, `medium`, `high`, `critical` |
| score | smallint NULL CHECK 0..100 | composite risk score — **not** a probability |
| summary | text | plain-language explanation |
| recommended_action | text | e.g. `verify_by_callback`, `do_not_pay_pending_verification`, `create_incident` |
| engine_version | text | |
| rule_set_version | text | |
| ai_used | boolean | |
| ai_provider, ai_model, ai_model_version | text NULL | |
| supersedes_id | uuid NULL FK self | re-assessment chain |
| created_by | uuid NULL | NULL = system |
| created_at | timestamptz | |

#### `risk_factors` (T)
`id`, `business_id`, `risk_assessment_id FK`, `code` (e.g. `R-PAY-001`, `A-URG-001`), `source_type` (`rule`, `ai`, `ml`), `source_ref` (rule ID + version or model ID + version), `severity` (`info`, `low`, `medium`, `high`, `critical`), `weight smallint`, `title`, `explanation`, `evidence_refs jsonb` (array of `{evidence_file_id, extraction_id, extracted_entity_id, locator}`), `extraction_confidence numeric(4,3) NULL`, `created_at`.

#### `risk_rule_configs` (T, P1) — *added during design*
`id`, `business_id`, `rule_code`, `enabled`, `severity_override NULL`, `params jsonb` (bounded, validated), `updated_by`, `updated_at`. Safety-critical rules (e.g. `R-PAY-001`) cannot be disabled.

### 4.6 Incident response (Module 7)

#### `incidents` (T)
`id`, `business_id`, `title`, `classification` (`bec`, `vendor_impersonation`, `invoice_fraud`, `payment_diversion`, `phishing_link`, `other`), `severity` (`low`…`critical`), `status` (`open`, `investigating`, `contained`, `reported`, `closed`), `assignee_id NULL`, `financial_impact_minor bigint NULL`, `currency`, `source_risk_assessment_id NULL`, `bank_contacted_at NULL`, `external_report_refs jsonb` (e.g. complaint numbers), `created_by`, `created_at`, `updated_at`, `closed_at`.

#### `incident_events` (T) — append-only timeline
`id`, `business_id`, `incident_id FK`, `event_type` (`created`, `status_changed`, `note`, `evidence_added`, `entity_linked`, `bank_contacted`, `report_filed`, `export_generated`, …), `occurred_at` (when it happened, may differ from `created_at`), `actor_id NULL`, `details jsonb`, `created_at`.

#### `incident_evidence` (T)
`incident_id`, `evidence_file_id`, `business_id`, `added_by`, `added_at`. PK `(incident_id, evidence_file_id)`.

#### `incident_entities` (T) — *added during design*
`incident_id`, `threat_entity_id`, `business_id`, `role` (`suspected_beneficiary`, `impersonated_vendor`, `sender`, `other`), `added_by`, `added_at`. Also links transactions via `threat_entities` of type `transaction`.

#### `incident_reports` (T, P1)
`id`, `business_id`, `incident_id`, `format` (`pdf`, `zip`), `storage_key`, `sha256`, `generated_by`, `generated_at`.

### 4.7 Security and operations

#### `audit_logs` (T, RLS; **implemented**)
`id`, `business_id` NULL (NULL = platform-level event such as registration or login), `actor_user_id` NULL,
`action` (CHECK dotted lowercase, e.g. `auth.login_succeeded`), `resource_type` (1–64 chars), `resource_id uuid`,
`metadata jsonb` (object), `created_at`. Indexes: `(business_id, created_at DESC)`, `(actor_user_id)`.
The app role has `INSERT, SELECT` only, so the log is append-only. The `audit` module strips metadata keys that look
sensitive (`password`, `token`, `secret`, `cookie`, `account_number`, `hash`). Not yet implemented: `ip_address`,
`user_agent`, `request_id`, `actor_type`, `actor_token_id`. Tamper-evident hash chain: OD-16.

Recorded today: `auth.user_registered`, `auth.login_succeeded`, `auth.login_failed` (reason only), `auth.logout`,
`business.created`, `membership.created`, `invitation.created`, `invitation.accepted`.

#### `security_events` (G/T)
`id`, `business_id NULL`, `user_id NULL`, `event_type` (`login_failed`, `login_succeeded`, `mfa_failed`, `session_revoked`, `rate_limited`, `csrf_rejected`, `malware_detected`, `rls_violation_attempt`), `severity`, `ip_address`, `details jsonb`, `created_at`.

#### `notifications` (T)
`id`, `business_id`, `recipient_user_id`, `kind`, `title`, `body`, `link_path`, `read_at NULL`, `created_at`.

## 5. Changes from the initial logical inventory

The project brief's table list was kept in full. Added during design: `email_verification_tokens`,
`mfa_recovery_codes`, `processing_jobs`, `approval_policies`, `risk_rule_configs`, `incident_entities`.
All additions are **Proposed** and may be revised when migrations are written.

Day 2 refinements (implemented): `users.full_name`/`status` became `name`/`account_status`; `businesses` uses
`business_name`/`business_type`/`business_metadata`; `auth_sessions` has no `csrf_secret_hash` (CSRF is derived) or
`mfa_verified_at` (MFA deferred); `invitations` gained `accepted_by`; `audit_logs` uses `resource_type`/`resource_id`.
