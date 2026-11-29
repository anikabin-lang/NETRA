-- Day 3: Vendor Intelligence Engine (Module 1).
--
-- Tables: vendors, vendor_contacts, vendor_domains, vendor_payment_methods (versioned, encrypted),
-- vendor_payment_change_requests (maker-checker), vendor_verification_events (append-only),
-- vendor_payment_records (user-recorded payment history; not bank-confirmed).
--
-- Rules (AGENTS.md §6 rule 16, docs/DATABASE_SCHEMA.md §4.2):
-- - Owned by netra_migrator. RLS ENABLED + FORCED on every table, keyed on netra_current_business_id()
--   (fails closed when the context is missing).
-- - Child rows reference their vendor through a COMPOSITE foreign key (business_id, vendor_id), so a
--   row can never point at another business's vendor, even if application code had a bug.
-- - netra_app gets SELECT/INSERT plus column-restricted UPDATE. No DELETE anywhere.
-- - Payment details are never stored in plaintext: AES-256-GCM ciphertext (application-level,
--   random 96-bit nonce, key version, AAD bound to business/vendor/method), a keyed HMAC-SHA-256
--   fingerprint (separate key) for matching, and a masked display value.
-- - Detail columns of payment methods and payment records are immutable (trigger + column grants);
--   only lifecycle columns change, along allowed transitions.

-- ---------------------------------------------------------------------------
-- vendors
-- ---------------------------------------------------------------------------
CREATE TABLE vendors (
    id                 uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id        uuid NOT NULL REFERENCES businesses (id),
    legal_name         text NOT NULL CHECK (char_length(btrim(legal_name)) BETWEEN 2 AND 200),
    legal_name_key     text NOT NULL CHECK (char_length(legal_name_key) BETWEEN 1 AND 200),
    display_name       text NOT NULL CHECK (char_length(btrim(display_name)) BETWEEN 1 AND 120),
    vendor_code        text CHECK (vendor_code ~ '^[A-Z0-9][A-Z0-9._/-]{0,39}$'),
    -- GSTIN: format + checksum validated by the application. Never "officially verified" (no
    -- external integration exists); `internally_verified` = attested by an authorised member.
    gstin              text CHECK (gstin ~ '^[0-9]{2}[A-Z]{5}[0-9]{4}[A-Z][1-9A-Z]Z[0-9A-Z]$'),
    gstin_status       text CHECK (gstin_status IN ('format_validated', 'internally_verified')),
    contact_email      citext CHECK (char_length(contact_email::text) <= 254),
    contact_phone      text CHECK (contact_phone ~ '^\+?[0-9]{8,15}$'),
    address            text CHECK (char_length(address) <= 500),
    notes              text CHECK (char_length(notes) <= 2000),
    status             text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive', 'suspended')),
    status_reason      text CHECK (char_length(status_reason) <= 500),
    onboarding_status  text NOT NULL DEFAULT 'pending' CHECK (onboarding_status IN ('pending', 'completed')),
    onboarded_by       uuid REFERENCES users (id),
    onboarded_at       timestamptz,
    created_by         uuid NOT NULL REFERENCES users (id),
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    row_version        integer NOT NULL DEFAULT 1 CHECK (row_version >= 1),
    CONSTRAINT vendors_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vendors_gstin_status_consistency CHECK ((gstin IS NULL) = (gstin_status IS NULL)),
    CONSTRAINT vendors_onboarding_consistency CHECK (
        (onboarding_status = 'completed') = (onboarded_by IS NOT NULL AND onboarded_at IS NOT NULL)),
    -- maker-checker: the person who registered a vendor cannot also complete its onboarding
    CONSTRAINT vendors_onboarding_four_eyes CHECK (onboarded_by IS NULL OR onboarded_by <> created_by)
);
CREATE UNIQUE INDEX vendors_business_gstin_key ON vendors (business_id, gstin) WHERE gstin IS NOT NULL;
CREATE UNIQUE INDEX vendors_business_code_key ON vendors (business_id, vendor_code) WHERE vendor_code IS NOT NULL;
CREATE INDEX vendors_business_name_idx ON vendors (business_id, legal_name_key);
CREATE INDEX vendors_business_display_idx ON vendors (business_id, lower(display_name));
CREATE TRIGGER vendors_touch_updated_at BEFORE UPDATE ON vendors
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- vendor_contacts: authorised people / channels at the vendor (one row per channel)
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_contacts (
    id                    uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id           uuid NOT NULL,
    vendor_id             uuid NOT NULL,
    kind                  text NOT NULL CHECK (kind IN ('email', 'phone')),
    contact_name          text CHECK (char_length(btrim(contact_name)) BETWEEN 1 AND 120),
    role_title            text CHECK (char_length(role_title) <= 120),
    value                 text NOT NULL CHECK (char_length(value) BETWEEN 3 AND 320),
    normalized_value      text NOT NULL CHECK (char_length(normalized_value) BETWEEN 3 AND 320),
    verification_status   text NOT NULL DEFAULT 'unverified' CHECK (verification_status IN (
                              'unverified', 'pending_verification', 'verified', 'rejected', 'expired', 'revoked')),
    verification_method   text CHECK (verification_method IN (
                              'callback_known_number', 'in_person', 'existing_contract', 'signed_letter',
                              'video_call', 'other')),
    verified_by           uuid REFERENCES users (id),
    verified_at           timestamptz,
    review_due_at         timestamptz,
    notes                 text CHECK (char_length(notes) <= 1000),
    created_by            uuid NOT NULL REFERENCES users (id),
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT vendor_contacts_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vendor_contacts_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vendor_contacts_unique_value UNIQUE (business_id, vendor_id, kind, normalized_value),
    CONSTRAINT vendor_contacts_verified_consistency CHECK (
        verification_status <> 'verified'
        OR (verified_by IS NOT NULL AND verified_at IS NOT NULL AND verification_method IS NOT NULL)),
    CONSTRAINT vendor_contacts_four_eyes CHECK (verified_by IS NULL OR verified_by <> created_by)
);
CREATE INDEX vendor_contacts_lookup_idx ON vendor_contacts (business_id, kind, normalized_value);
CREATE TRIGGER vendor_contacts_touch_updated_at BEFORE UPDATE ON vendor_contacts
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- vendor_domains: exact normalised (ASCII/punycode) domains; subdomains only when allowed
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_domains (
    id                    uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id           uuid NOT NULL,
    vendor_id             uuid NOT NULL,
    domain                text NOT NULL CHECK (domain ~ '^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$'
                                               AND char_length(domain) <= 253),
    domain_unicode        text NOT NULL CHECK (char_length(domain_unicode) <= 253),
    allow_subdomains      boolean NOT NULL DEFAULT false,
    verification_status   text NOT NULL DEFAULT 'unverified' CHECK (verification_status IN (
                              'unverified', 'pending_verification', 'verified', 'rejected', 'expired', 'revoked')),
    verification_method   text CHECK (verification_method IN (
                              'callback_known_number', 'in_person', 'existing_contract', 'signed_letter',
                              'video_call', 'other')),
    verified_by           uuid REFERENCES users (id),
    verified_at           timestamptz,
    review_due_at         timestamptz,
    notes                 text CHECK (char_length(notes) <= 1000),
    created_by            uuid NOT NULL REFERENCES users (id),
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT vendor_domains_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vendor_domains_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vendor_domains_unique_value UNIQUE (business_id, vendor_id, domain),
    CONSTRAINT vendor_domains_verified_consistency CHECK (
        verification_status <> 'verified'
        OR (verified_by IS NOT NULL AND verified_at IS NOT NULL AND verification_method IS NOT NULL)),
    CONSTRAINT vendor_domains_four_eyes CHECK (verified_by IS NULL OR verified_by <> created_by)
);
CREATE INDEX vendor_domains_lookup_idx ON vendor_domains (business_id, domain);
CREATE TRIGGER vendor_domains_touch_updated_at BEFORE UPDATE ON vendor_domains
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- vendor_payment_methods: versioned; details immutable; new versions start pending
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_payment_methods (
    id                      uuid PRIMARY KEY,
    business_id             uuid NOT NULL,
    vendor_id               uuid NOT NULL,
    lineage_id              uuid NOT NULL,
    version                 integer NOT NULL CHECK (version BETWEEN 1 AND 10000),
    supersedes_id           uuid,
    method_type             text NOT NULL CHECK (method_type IN ('bank_account', 'upi')),
    purpose                 text NOT NULL DEFAULT 'vendor_payments' CHECK (purpose ~ '^[a-z][a-z_]{2,39}$'),
    is_primary              boolean NOT NULL,
    status                  text NOT NULL DEFAULT 'pending_verification' CHECK (status IN (
                                'pending_verification', 'active', 'superseded', 'rejected', 'cancelled', 'revoked')),
    beneficiary_name        text NOT NULL CHECK (char_length(btrim(beneficiary_name)) BETWEEN 2 AND 140),
    bank_name               text CHECK (char_length(bank_name) <= 120),
    ifsc                    text CHECK (ifsc ~ '^[A-Z]{4}0[A-Z0-9]{6}$'),
    -- AES-256-GCM over the normalised account number / UPI ID.
    -- AAD = 'netra.vpm.v1|' || business_id || '|' || vendor_id || '|' || id || '|' || method_type
    secret_ciphertext       bytea NOT NULL CHECK (octet_length(secret_ciphertext) BETWEEN 17 AND 512),
    secret_nonce            bytea NOT NULL CHECK (octet_length(secret_nonce) = 12),
    secret_key_version      smallint NOT NULL CHECK (secret_key_version > 0),
    -- HMAC-SHA-256 with a per-business subkey of the separate fingerprint key.
    secret_fingerprint      bytea NOT NULL CHECK (octet_length(secret_fingerprint) = 32),
    fingerprint_key_version smallint NOT NULL CHECK (fingerprint_key_version > 0),
    display_masked          text NOT NULL CHECK (char_length(display_masked) BETWEEN 4 AND 80),
    account_last4           text CHECK (account_last4 ~ '^[0-9]{4}$'),
    account_length          smallint CHECK (account_length BETWEEN 9 AND 18),
    upi_handle              text CHECK (upi_handle ~ '^[a-z0-9]{2,64}$'),
    source                  text NOT NULL DEFAULT 'change_request' CHECK (source IN ('change_request')),
    evidence_sha256         text CHECK (evidence_sha256 ~ '^[0-9a-f]{64}$'),
    created_by              uuid NOT NULL REFERENCES users (id),
    created_at              timestamptz NOT NULL DEFAULT now(),
    verified_by             uuid REFERENCES users (id),
    verified_at             timestamptz,
    approved_by             uuid REFERENCES users (id),
    approved_at             timestamptz,
    effective_at            timestamptz,
    superseded_at           timestamptz,
    status_changed_at       timestamptz NOT NULL DEFAULT now(),
    status_reason           text CHECK (char_length(status_reason) <= 500),
    CONSTRAINT vpm_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vpm_supersedes_fk FOREIGN KEY (business_id, supersedes_id) REFERENCES vendor_payment_methods (business_id, id),
    CONSTRAINT vpm_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vpm_lineage_version_key UNIQUE (lineage_id, version),
    CONSTRAINT vpm_type_fields CHECK (
        (method_type = 'bank_account' AND ifsc IS NOT NULL AND account_last4 IS NOT NULL
             AND account_length IS NOT NULL AND upi_handle IS NULL)
        OR (method_type = 'upi' AND ifsc IS NULL AND account_last4 IS NULL AND account_length IS NULL
             AND upi_handle IS NOT NULL)),
    CONSTRAINT vpm_first_version CHECK ((version = 1) = (supersedes_id IS NULL)),
    CONSTRAINT vpm_active_requires_approval CHECK (
        status NOT IN ('active', 'superseded')
        OR (verified_by IS NOT NULL AND approved_by IS NOT NULL AND effective_at IS NOT NULL)),
    CONSTRAINT vpm_four_eyes CHECK (
        (approved_by IS NULL OR (approved_by <> created_by AND approved_by <> verified_by))
        AND (verified_by IS NULL OR verified_by <> created_by))
);
-- At most one active primary method per vendor and payment purpose.
CREATE UNIQUE INDEX vpm_one_active_primary ON vendor_payment_methods (business_id, vendor_id, purpose)
    WHERE status = 'active' AND is_primary;
-- The same beneficiary cannot be active twice for one vendor.
CREATE UNIQUE INDEX vpm_one_active_per_fingerprint ON vendor_payment_methods (business_id, vendor_id, secret_fingerprint)
    WHERE status = 'active';
-- Only one pending successor per version.
CREATE UNIQUE INDEX vpm_one_successor ON vendor_payment_methods (supersedes_id)
    WHERE supersedes_id IS NOT NULL AND status IN ('pending_verification', 'active');
CREATE INDEX vpm_fingerprint_idx ON vendor_payment_methods (business_id, secret_fingerprint);
CREATE INDEX vpm_vendor_idx ON vendor_payment_methods (business_id, vendor_id, lineage_id, version);

CREATE FUNCTION netra_vpm_guard() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF (NEW.id, NEW.business_id, NEW.vendor_id, NEW.lineage_id, NEW.version, NEW.supersedes_id, NEW.method_type,
        NEW.purpose, NEW.is_primary, NEW.beneficiary_name, NEW.bank_name, NEW.ifsc, NEW.secret_ciphertext,
        NEW.secret_nonce, NEW.secret_key_version, NEW.secret_fingerprint, NEW.fingerprint_key_version,
        NEW.display_masked, NEW.account_last4, NEW.account_length, NEW.upi_handle, NEW.source,
        NEW.evidence_sha256, NEW.created_by, NEW.created_at)
       IS DISTINCT FROM
       (OLD.id, OLD.business_id, OLD.vendor_id, OLD.lineage_id, OLD.version, OLD.supersedes_id, OLD.method_type,
        OLD.purpose, OLD.is_primary, OLD.beneficiary_name, OLD.bank_name, OLD.ifsc, OLD.secret_ciphertext,
        OLD.secret_nonce, OLD.secret_key_version, OLD.secret_fingerprint, OLD.fingerprint_key_version,
        OLD.display_masked, OLD.account_last4, OLD.account_length, OLD.upi_handle, OLD.source,
        OLD.evidence_sha256, OLD.created_by, OLD.created_at) THEN
        RAISE EXCEPTION 'payment method details are immutable; create a new version' USING ERRCODE = 'P0001';
    END IF;
    IF NEW.status IS DISTINCT FROM OLD.status AND NOT (
           (OLD.status = 'pending_verification' AND NEW.status IN ('active', 'rejected', 'cancelled'))
        OR (OLD.status = 'active' AND NEW.status IN ('superseded', 'revoked'))) THEN
        RAISE EXCEPTION 'illegal payment method status transition % -> %', OLD.status, NEW.status
            USING ERRCODE = 'P0001';
    END IF;
    IF NEW.status IS DISTINCT FROM OLD.status THEN
        NEW.status_changed_at := now();
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER vpm_guard BEFORE UPDATE ON vendor_payment_methods
    FOR EACH ROW EXECUTE FUNCTION netra_vpm_guard();

-- ---------------------------------------------------------------------------
-- vendor_payment_change_requests: maker-checker workflow for every new payment method
--   verification_pending -> awaiting_approval -> approved
--   verification_pending | awaiting_approval -> rejected | cancelled | expired
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_payment_change_requests (
    id                          uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id                 uuid NOT NULL,
    vendor_id                   uuid NOT NULL,
    change_type                 text NOT NULL CHECK (change_type IN ('add_payment_method', 'replace_payment_method')),
    proposed_payment_method_id  uuid NOT NULL,
    previous_payment_method_id  uuid,
    reason                      text NOT NULL CHECK (char_length(btrim(reason)) BETWEEN 5 AND 1000),
    request_channel             text NOT NULL CHECK (request_channel IN (
                                    'email', 'phone', 'letter', 'in_person', 'messaging_app', 'vendor_portal', 'other')),
    evidence_sha256             text CHECK (evidence_sha256 ~ '^[0-9a-f]{64}$'),
    evidence_note               text CHECK (char_length(evidence_note) <= 500),
    status                      text NOT NULL DEFAULT 'verification_pending' CHECK (status IN (
                                    'verification_pending', 'awaiting_approval', 'approved', 'rejected',
                                    'cancelled', 'expired')),
    requested_by                uuid NOT NULL REFERENCES users (id),
    requested_at                timestamptz NOT NULL DEFAULT now(),
    verified_by                 uuid REFERENCES users (id),
    verified_at                 timestamptz,
    verification_method         text CHECK (verification_method IN (
                                    'callback_known_number', 'verified_email_thread', 'in_person', 'video_call')),
    verification_contact_id     uuid,
    verification_notes          text CHECK (char_length(verification_notes) <= 1000),
    details_confirmed           boolean NOT NULL DEFAULT false,
    decided_by                  uuid REFERENCES users (id),
    decided_at                  timestamptz,
    decision_reason             text CHECK (char_length(decision_reason) <= 1000),
    expires_at                  timestamptz NOT NULL,
    row_version                 integer NOT NULL DEFAULT 1 CHECK (row_version >= 1),
    updated_at                  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT vpcr_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vpcr_proposed_fk FOREIGN KEY (business_id, proposed_payment_method_id)
        REFERENCES vendor_payment_methods (business_id, id),
    CONSTRAINT vpcr_previous_fk FOREIGN KEY (business_id, previous_payment_method_id)
        REFERENCES vendor_payment_methods (business_id, id),
    CONSTRAINT vpcr_contact_fk FOREIGN KEY (business_id, verification_contact_id)
        REFERENCES vendor_contacts (business_id, id),
    CONSTRAINT vpcr_proposed_key UNIQUE (proposed_payment_method_id),
    CONSTRAINT vpcr_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vpcr_previous_iff_replace CHECK (
        (change_type = 'replace_payment_method') = (previous_payment_method_id IS NOT NULL)),
    CONSTRAINT vpcr_expiry_after_request CHECK (expires_at > requested_at),
    CONSTRAINT vpcr_verification_consistency CHECK (
        (verified_by IS NULL) = (verified_at IS NULL)
        AND (verified_by IS NULL OR (verification_method IS NOT NULL AND verification_contact_id IS NOT NULL
                                     AND details_confirmed))),
    CONSTRAINT vpcr_states_need_verification CHECK (
        status NOT IN ('awaiting_approval', 'approved') OR verified_by IS NOT NULL),
    CONSTRAINT vpcr_approved_needs_decider CHECK (status <> 'approved' OR decided_by IS NOT NULL),
    CONSTRAINT vpcr_rejected_needs_reason CHECK (status <> 'rejected' OR (decided_by IS NOT NULL AND decision_reason IS NOT NULL)),
    -- maker-checker: requester, verifier and approver are three different people
    CONSTRAINT vpcr_four_eyes CHECK (
        (verified_by IS NULL OR verified_by <> requested_by)
        AND (status <> 'approved' OR (decided_by <> requested_by AND decided_by <> verified_by)))
);
-- Duplicate-change protection: one open payment change per vendor.
CREATE UNIQUE INDEX vpcr_one_open_per_vendor ON vendor_payment_change_requests (business_id, vendor_id)
    WHERE status IN ('verification_pending', 'awaiting_approval');
CREATE INDEX vpcr_business_status_idx ON vendor_payment_change_requests (business_id, status, requested_at DESC);
CREATE TRIGGER vpcr_touch_updated_at BEFORE UPDATE ON vendor_payment_change_requests
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

CREATE FUNCTION netra_vpcr_guard() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF (NEW.id, NEW.business_id, NEW.vendor_id, NEW.change_type, NEW.proposed_payment_method_id,
        NEW.previous_payment_method_id, NEW.reason, NEW.request_channel, NEW.evidence_sha256, NEW.evidence_note,
        NEW.requested_by, NEW.requested_at, NEW.expires_at)
       IS DISTINCT FROM
       (OLD.id, OLD.business_id, OLD.vendor_id, OLD.change_type, OLD.proposed_payment_method_id,
        OLD.previous_payment_method_id, OLD.reason, OLD.request_channel, OLD.evidence_sha256, OLD.evidence_note,
        OLD.requested_by, OLD.requested_at, OLD.expires_at) THEN
        RAISE EXCEPTION 'change request content is immutable' USING ERRCODE = 'P0001';
    END IF;
    IF NEW.status IS DISTINCT FROM OLD.status AND NOT (
           (OLD.status = 'verification_pending'
                AND NEW.status IN ('awaiting_approval', 'rejected', 'cancelled', 'expired'))
        OR (OLD.status = 'awaiting_approval' AND NEW.status IN ('approved', 'rejected', 'cancelled', 'expired'))) THEN
        RAISE EXCEPTION 'illegal change request transition % -> %', OLD.status, NEW.status USING ERRCODE = 'P0001';
    END IF;
    IF OLD.verified_by IS NOT NULL AND (NEW.verified_by, NEW.verified_at, NEW.verification_method,
                                        NEW.verification_contact_id)
        IS DISTINCT FROM (OLD.verified_by, OLD.verified_at, OLD.verification_method, OLD.verification_contact_id) THEN
        RAISE EXCEPTION 'a recorded verification cannot be changed' USING ERRCODE = 'P0001';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER vpcr_guard BEFORE UPDATE ON vendor_payment_change_requests
    FOR EACH ROW EXECUTE FUNCTION netra_vpcr_guard();

-- ---------------------------------------------------------------------------
-- vendor_verification_events: append-only attestation log (who verified what, how, when)
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_verification_events (
    id                  uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id         uuid NOT NULL,
    vendor_id           uuid NOT NULL,
    subject_type        text NOT NULL CHECK (subject_type IN (
                            'vendor', 'contact', 'domain', 'payment_method', 'payment_change_request', 'payment_record')),
    subject_id          uuid NOT NULL,
    action              text NOT NULL CHECK (action ~ '^[a-z][a-z_]{2,48}$'),
    method              text CHECK (char_length(method) <= 48),
    trusted_contact_id  uuid,
    evidence_sha256     text CHECK (evidence_sha256 ~ '^[0-9a-f]{64}$'),
    notes               text CHECK (char_length(notes) <= 1000),
    actor_id            uuid NOT NULL REFERENCES users (id),
    created_at          timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT vve_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vve_contact_fk FOREIGN KEY (business_id, trusted_contact_id) REFERENCES vendor_contacts (business_id, id)
);
CREATE INDEX vve_subject_idx ON vendor_verification_events (business_id, subject_type, subject_id, created_at);
CREATE INDEX vve_vendor_idx ON vendor_verification_events (business_id, vendor_id, created_at DESC);

-- ---------------------------------------------------------------------------
-- vendor_payment_records: payment history observations (user-entered; NOT bank-confirmed)
-- Corrections create a new record (corrects_id) and mark the old one `corrected`.
-- ---------------------------------------------------------------------------
CREATE TABLE vendor_payment_records (
    id                            uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id                   uuid NOT NULL,
    vendor_id                     uuid NOT NULL,
    amount_minor                  bigint NOT NULL CHECK (amount_minor > 0 AND amount_minor < 100000000000000),
    currency                      char(3) NOT NULL DEFAULT 'INR' CHECK (currency ~ '^[A-Z]{3}$'),
    paid_on                       date NOT NULL CHECK (paid_on >= DATE '2000-01-01'),
    invoice_reference             text CHECK (char_length(btrim(invoice_reference)) BETWEEN 1 AND 64),
    invoice_reference_normalized  text CHECK (invoice_reference_normalized ~ '^[A-Z0-9]{1,64}$'),
    payment_method_id             uuid,
    transaction_reference_masked  text CHECK (char_length(transaction_reference_masked) <= 40),
    payment_status                text NOT NULL CHECK (payment_status IN ('completed', 'failed', 'reversed', 'unknown')),
    source                        text NOT NULL DEFAULT 'user_entered' CHECK (source IN ('user_entered', 'imported')),
    verification_status           text NOT NULL DEFAULT 'unverified' CHECK (verification_status IN ('unverified', 'verified')),
    verified_by                   uuid REFERENCES users (id),
    verified_at                   timestamptz,
    record_status                 text NOT NULL DEFAULT 'current' CHECK (record_status IN ('current', 'corrected', 'voided')),
    corrects_id                   uuid,
    correction_reason             text CHECK (char_length(btrim(correction_reason)) BETWEEN 5 AND 500),
    status_reason                 text CHECK (char_length(status_reason) <= 500),
    evidence_sha256               text CHECK (evidence_sha256 ~ '^[0-9a-f]{64}$'),
    notes                         text CHECK (char_length(notes) <= 1000),
    created_by                    uuid NOT NULL REFERENCES users (id),
    created_at                    timestamptz NOT NULL DEFAULT now(),
    status_changed_at             timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT vpr_vendor_fk FOREIGN KEY (business_id, vendor_id) REFERENCES vendors (business_id, id),
    CONSTRAINT vpr_method_fk FOREIGN KEY (business_id, payment_method_id) REFERENCES vendor_payment_methods (business_id, id),
    CONSTRAINT vpr_corrects_fk FOREIGN KEY (business_id, corrects_id) REFERENCES vendor_payment_records (business_id, id),
    CONSTRAINT vpr_business_id_key UNIQUE (business_id, id),
    CONSTRAINT vpr_invoice_consistency CHECK ((invoice_reference IS NULL) = (invoice_reference_normalized IS NULL)),
    CONSTRAINT vpr_correction_consistency CHECK ((corrects_id IS NULL) = (correction_reason IS NULL)),
    CONSTRAINT vpr_verified_consistency CHECK (
        (verification_status = 'verified') = (verified_by IS NOT NULL AND verified_at IS NOT NULL)),
    CONSTRAINT vpr_four_eyes CHECK (verified_by IS NULL OR verified_by <> created_by)
);
CREATE UNIQUE INDEX vpr_one_correction ON vendor_payment_records (corrects_id) WHERE corrects_id IS NOT NULL;
CREATE INDEX vpr_invoice_idx ON vendor_payment_records (business_id, vendor_id, invoice_reference_normalized);
CREATE INDEX vpr_vendor_date_idx ON vendor_payment_records (business_id, vendor_id, paid_on DESC);

CREATE FUNCTION netra_vpr_guard() RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF (NEW.id, NEW.business_id, NEW.vendor_id, NEW.amount_minor, NEW.currency, NEW.paid_on, NEW.invoice_reference,
        NEW.invoice_reference_normalized, NEW.payment_method_id, NEW.transaction_reference_masked,
        NEW.payment_status, NEW.source, NEW.corrects_id, NEW.correction_reason, NEW.evidence_sha256, NEW.notes,
        NEW.created_by, NEW.created_at)
       IS DISTINCT FROM
       (OLD.id, OLD.business_id, OLD.vendor_id, OLD.amount_minor, OLD.currency, OLD.paid_on, OLD.invoice_reference,
        OLD.invoice_reference_normalized, OLD.payment_method_id, OLD.transaction_reference_masked,
        OLD.payment_status, OLD.source, OLD.corrects_id, OLD.correction_reason, OLD.evidence_sha256, OLD.notes,
        OLD.created_by, OLD.created_at) THEN
        RAISE EXCEPTION 'payment records are immutable; record a correction instead' USING ERRCODE = 'P0001';
    END IF;
    IF NEW.record_status IS DISTINCT FROM OLD.record_status
       AND NOT (OLD.record_status = 'current' AND NEW.record_status IN ('corrected', 'voided')) THEN
        RAISE EXCEPTION 'illegal payment record transition % -> %', OLD.record_status, NEW.record_status
            USING ERRCODE = 'P0001';
    END IF;
    IF OLD.verification_status = 'verified' AND NEW.verification_status <> 'verified' THEN
        RAISE EXCEPTION 'a verification cannot be withdrawn' USING ERRCODE = 'P0001';
    END IF;
    IF (NEW.record_status, NEW.verification_status) IS DISTINCT FROM (OLD.record_status, OLD.verification_status) THEN
        NEW.status_changed_at := now();
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER vpr_guard BEFORE UPDATE ON vendor_payment_records
    FOR EACH ROW EXECUTE FUNCTION netra_vpr_guard();

-- ---------------------------------------------------------------------------
-- Row-Level Security: every table is confined to the active business (fails closed).
-- ---------------------------------------------------------------------------
ALTER TABLE vendors                        ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendors                        FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_contacts                ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_contacts                FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_domains                 ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_domains                 FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_methods         ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_methods         FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_change_requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_change_requests FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_verification_events     ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_verification_events     FORCE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_records         ENABLE ROW LEVEL SECURITY;
ALTER TABLE vendor_payment_records         FORCE ROW LEVEL SECURITY;

CREATE POLICY vendors_select ON vendors FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vendors_insert ON vendors FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vendors_update ON vendors FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vendor_contacts_select ON vendor_contacts FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vendor_contacts_insert ON vendor_contacts FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vendor_contacts_update ON vendor_contacts FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vendor_domains_select ON vendor_domains FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vendor_domains_insert ON vendor_domains FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vendor_domains_update ON vendor_domains FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vpm_select ON vendor_payment_methods FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vpm_insert ON vendor_payment_methods FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vpm_update ON vendor_payment_methods FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vpcr_select ON vendor_payment_change_requests FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vpcr_insert ON vendor_payment_change_requests FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vpcr_update ON vendor_payment_change_requests FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vve_select ON vendor_verification_events FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vve_insert ON vendor_verification_events FOR INSERT WITH CHECK (business_id = netra_current_business_id());

CREATE POLICY vpr_select ON vendor_payment_records FOR SELECT USING (business_id = netra_current_business_id());
CREATE POLICY vpr_insert ON vendor_payment_records FOR INSERT WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY vpr_update ON vendor_payment_records FOR UPDATE
    USING (business_id = netra_current_business_id()) WITH CHECK (business_id = netra_current_business_id());

-- ---------------------------------------------------------------------------
-- Least-privilege grants (no DELETE; UPDATE limited to lifecycle columns)
-- ---------------------------------------------------------------------------
GRANT EXECUTE ON FUNCTION netra_vpm_guard(), netra_vpcr_guard(), netra_vpr_guard() TO netra_app;

GRANT SELECT, INSERT ON vendors TO netra_app;
GRANT UPDATE (legal_name, legal_name_key, display_name, vendor_code, gstin, gstin_status, contact_email,
              contact_phone, address, notes, status, status_reason, onboarding_status, onboarded_by,
              onboarded_at, row_version) ON vendors TO netra_app;

GRANT SELECT, INSERT ON vendor_contacts TO netra_app;
GRANT UPDATE (contact_name, role_title, verification_status, verification_method, verified_by, verified_at,
              review_due_at, notes) ON vendor_contacts TO netra_app;

GRANT SELECT, INSERT ON vendor_domains TO netra_app;
GRANT UPDATE (allow_subdomains, verification_status, verification_method, verified_by, verified_at,
              review_due_at, notes) ON vendor_domains TO netra_app;

GRANT SELECT, INSERT ON vendor_payment_methods TO netra_app;
GRANT UPDATE (status, status_reason, verified_by, verified_at, approved_by, approved_at, effective_at,
              superseded_at) ON vendor_payment_methods TO netra_app;

GRANT SELECT, INSERT ON vendor_payment_change_requests TO netra_app;
GRANT UPDATE (status, verified_by, verified_at, verification_method, verification_contact_id,
              verification_notes, details_confirmed, decided_by, decided_at, decision_reason, row_version)
    ON vendor_payment_change_requests TO netra_app;

GRANT SELECT, INSERT ON vendor_verification_events TO netra_app;

GRANT SELECT, INSERT ON vendor_payment_records TO netra_app;
GRANT UPDATE (verification_status, verified_by, verified_at, record_status, status_reason)
    ON vendor_payment_records TO netra_app;
