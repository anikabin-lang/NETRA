-- Day 2: identity, business workspaces, memberships, sessions, invitations, audit logs.
--
-- Ownership: every object here is created and owned by netra_migrator.
-- The runtime role netra_app gets only the privileges granted at the end.
--
-- Tenant isolation (docs/DATABASE_SCHEMA.md §2):
--   The backend first authenticates the user and verifies their membership in
--   the requested business. Only then does it run, inside the request
--   transaction:
--     SELECT set_config('app.current_user_id', '<uuid>', true),
--            set_config('app.current_business_id', '<uuid>', true);
--   `true` makes the settings transaction-local: they disappear at COMMIT or
--   ROLLBACK, so pooled connections cannot carry tenant context between
--   requests. These settings do not authenticate anything on their own.

-- ---------------------------------------------------------------------------
-- Context helpers (fail closed: unset or empty → NULL → policies match nothing)
-- ---------------------------------------------------------------------------
CREATE FUNCTION netra_current_business_id() RETURNS uuid
LANGUAGE sql STABLE PARALLEL SAFE
AS $$ SELECT nullif(current_setting('app.current_business_id', true), '')::uuid $$;

CREATE FUNCTION netra_current_user_id() RETURNS uuid
LANGUAGE sql STABLE PARALLEL SAFE
AS $$ SELECT nullif(current_setting('app.current_user_id', true), '')::uuid $$;

-- SHA-256 (hex) of an invitation token presented by the accepting user.
CREATE FUNCTION netra_invitation_token_hash() RETURNS bytea
LANGUAGE sql STABLE PARALLEL SAFE
AS $$ SELECT decode(nullif(current_setting('app.invitation_token_hash', true), ''), 'hex') $$;

CREATE FUNCTION netra_touch_updated_at() RETURNS trigger
LANGUAGE plpgsql
AS $$ BEGIN NEW.updated_at := now(); RETURN NEW; END $$;

-- ---------------------------------------------------------------------------
-- users (global identity; not tenant-scoped, so no RLS; see DATABASE_SCHEMA §2)
-- ---------------------------------------------------------------------------
CREATE TABLE users (
    id                uuid PRIMARY KEY DEFAULT uuidv7(),
    name              text NOT NULL CHECK (char_length(btrim(name)) BETWEEN 1 AND 100),
    email             citext NOT NULL,
    password_hash     text NOT NULL CHECK (password_hash LIKE '$argon2id$%'),
    account_status    text NOT NULL DEFAULT 'active'
                      CHECK (account_status IN ('active', 'locked', 'disabled')),
    email_verified_at timestamptz,
    last_login_at     timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT users_email_key UNIQUE (email),
    CONSTRAINT users_email_normalised CHECK (
        email::text = lower(btrim(email::text))
        AND char_length(email::text) BETWEEN 3 AND 254
        AND position('@' IN email::text) > 1
    )
);
CREATE TRIGGER users_touch_updated_at BEFORE UPDATE ON users
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- businesses (tenant root)
-- ---------------------------------------------------------------------------
CREATE TABLE businesses (
    id                uuid PRIMARY KEY DEFAULT uuidv7(),
    business_name     text NOT NULL CHECK (char_length(btrim(business_name)) BETWEEN 2 AND 200),
    business_type     text NOT NULL DEFAULT 'other' CHECK (business_type IN (
                          'sole_proprietorship', 'partnership', 'llp',
                          'private_limited', 'public_limited', 'other')),
    business_metadata jsonb NOT NULL DEFAULT '{}'::jsonb
                      CHECK (jsonb_typeof(business_metadata) = 'object'),
    created_by        uuid NOT NULL REFERENCES users (id),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX businesses_created_by_idx ON businesses (created_by);
CREATE TRIGGER businesses_touch_updated_at BEFORE UPDATE ON businesses
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- business_memberships
-- ---------------------------------------------------------------------------
CREATE TABLE business_memberships (
    id          uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id uuid NOT NULL REFERENCES businesses (id),
    user_id     uuid NOT NULL REFERENCES users (id),
    role        text NOT NULL CHECK (role IN ('owner', 'admin', 'finance_operator', 'approver_auditor')),
    status      text NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended', 'removed')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT business_memberships_business_user_key UNIQUE (business_id, user_id)
);
CREATE INDEX business_memberships_user_idx ON business_memberships (user_id) WHERE status = 'active';
CREATE TRIGGER business_memberships_touch_updated_at BEFORE UPDATE ON business_memberships
    FOR EACH ROW EXECUTE FUNCTION netra_touch_updated_at();

-- ---------------------------------------------------------------------------
-- auth_sessions (global; the raw token is never stored, only its SHA-256)
-- ---------------------------------------------------------------------------
CREATE TABLE auth_sessions (
    id                 uuid PRIMARY KEY DEFAULT uuidv7(),
    user_id            uuid NOT NULL REFERENCES users (id),
    session_token_hash bytea NOT NULL CHECK (octet_length(session_token_hash) = 32),
    expires_at         timestamptz NOT NULL,
    revoked_at         timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now(),
    last_used_at       timestamptz NOT NULL DEFAULT now(),
    ip_address         inet,
    user_agent         text CHECK (char_length(user_agent) <= 512),
    CONSTRAINT auth_sessions_token_hash_key UNIQUE (session_token_hash),
    CONSTRAINT auth_sessions_expiry_after_creation CHECK (expires_at > created_at)
);
CREATE INDEX auth_sessions_user_active_idx ON auth_sessions (user_id) WHERE revoked_at IS NULL;

-- ---------------------------------------------------------------------------
-- invitations (tenant-owned; only the token hash is stored)
-- ---------------------------------------------------------------------------
CREATE TABLE invitations (
    id          uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id uuid NOT NULL REFERENCES businesses (id),
    email       citext NOT NULL CHECK (email::text = lower(btrim(email::text)) AND position('@' IN email::text) > 1),
    -- `owner` cannot be granted by invitation (ownership comes only from creating a business).
    role        text NOT NULL CHECK (role IN ('admin', 'finance_operator', 'approver_auditor')),
    token_hash  bytea NOT NULL CHECK (octet_length(token_hash) = 32),
    status      text NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'revoked')),
    invited_by  uuid NOT NULL REFERENCES users (id),
    expires_at  timestamptz NOT NULL,
    accepted_by uuid REFERENCES users (id),
    accepted_at timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT invitations_token_hash_key UNIQUE (token_hash),
    CONSTRAINT invitations_expiry_after_creation CHECK (expires_at > created_at),
    CONSTRAINT invitations_accepted_consistency CHECK (
        (status = 'accepted') = (accepted_by IS NOT NULL AND accepted_at IS NOT NULL))
);
CREATE UNIQUE INDEX invitations_one_pending_per_email ON invitations (business_id, email) WHERE status = 'pending';

-- ---------------------------------------------------------------------------
-- audit_logs (append-only for the application)
-- ---------------------------------------------------------------------------
CREATE TABLE audit_logs (
    id            uuid PRIMARY KEY DEFAULT uuidv7(),
    business_id   uuid REFERENCES businesses (id),
    actor_user_id uuid REFERENCES users (id),
    action        text NOT NULL CHECK (action ~ '^[a-z][a-z_]*(\.[a-z][a-z_]*)+$'),
    resource_type text NOT NULL CHECK (char_length(resource_type) BETWEEN 1 AND 64),
    resource_id   uuid,
    metadata      jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(metadata) = 'object'),
    created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_logs_business_created_idx ON audit_logs (business_id, created_at DESC);
CREATE INDEX audit_logs_actor_idx ON audit_logs (actor_user_id);

-- ---------------------------------------------------------------------------
-- Row-Level Security
-- FORCE makes policies apply to the table owner (netra_migrator) as well.
-- netra_app is never the owner and has no BYPASSRLS.
-- ---------------------------------------------------------------------------
ALTER TABLE businesses           ENABLE ROW LEVEL SECURITY;
ALTER TABLE businesses           FORCE ROW LEVEL SECURITY;
ALTER TABLE business_memberships ENABLE ROW LEVEL SECURITY;
ALTER TABLE business_memberships FORCE ROW LEVEL SECURITY;
ALTER TABLE invitations          ENABLE ROW LEVEL SECURITY;
ALTER TABLE invitations          FORCE ROW LEVEL SECURITY;
ALTER TABLE audit_logs           ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_logs           FORCE ROW LEVEL SECURITY;

-- businesses: in a tenant transaction, only the active business is visible.
-- Without tenant context (e.g. "list my workspaces"), only businesses where the
-- current user has an active membership are visible.
CREATE POLICY businesses_select ON businesses FOR SELECT
    USING (CASE
        WHEN netra_current_business_id() IS NOT NULL THEN id = netra_current_business_id()
        ELSE EXISTS (SELECT 1 FROM business_memberships m
                     WHERE m.business_id = businesses.id
                       AND m.user_id = netra_current_user_id()
                       AND m.status = 'active')
    END);
CREATE POLICY businesses_insert ON businesses FOR INSERT
    WITH CHECK (id = netra_current_business_id() AND created_by = netra_current_user_id());
CREATE POLICY businesses_update ON businesses FOR UPDATE
    USING (id = netra_current_business_id())
    WITH CHECK (id = netra_current_business_id());

-- business_memberships: tenant context → that business only; otherwise the
-- current user's own memberships (needed to verify membership before the
-- tenant context can be set).
CREATE POLICY memberships_select ON business_memberships FOR SELECT
    USING (CASE
        WHEN netra_current_business_id() IS NOT NULL THEN business_id = netra_current_business_id()
        ELSE user_id = netra_current_user_id()
    END);
CREATE POLICY memberships_insert ON business_memberships FOR INSERT
    WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY memberships_update ON business_memberships FOR UPDATE
    USING (business_id = netra_current_business_id())
    WITH CHECK (business_id = netra_current_business_id());

-- invitations: tenant-scoped, plus a narrow lookup by the hash of a token the
-- accepting user presented (no tenant context yet at that point).
CREATE POLICY invitations_select ON invitations FOR SELECT
    USING (CASE
        WHEN netra_current_business_id() IS NOT NULL THEN business_id = netra_current_business_id()
        ELSE token_hash = netra_invitation_token_hash()
    END);
CREATE POLICY invitations_insert ON invitations FOR INSERT
    WITH CHECK (business_id = netra_current_business_id());
CREATE POLICY invitations_update ON invitations FOR UPDATE
    USING (business_id = netra_current_business_id())
    WITH CHECK (business_id = netra_current_business_id());

-- audit_logs: read events of the active business, or (without tenant
-- context) the current user's own platform-level events such as sign-ins.
-- Insert either a platform-level event (no business) or one for the active business.
CREATE POLICY audit_logs_select ON audit_logs FOR SELECT
    USING (CASE
        WHEN netra_current_business_id() IS NOT NULL THEN business_id = netra_current_business_id()
        ELSE business_id IS NULL AND actor_user_id = netra_current_user_id()
    END);
CREATE POLICY audit_logs_insert ON audit_logs FOR INSERT
    WITH CHECK (business_id IS NULL OR business_id = netra_current_business_id());

-- ---------------------------------------------------------------------------
-- Least-privilege grants for the runtime role. No DELETE anywhere; no TRUNCATE,
-- REFERENCES or TRIGGER. UPDATE is column-restricted. No sequences are used
-- (UUID keys), so no sequence privileges are needed.
-- ---------------------------------------------------------------------------
GRANT EXECUTE ON FUNCTION netra_current_business_id(), netra_current_user_id(),
                          netra_invitation_token_hash(), netra_touch_updated_at()
    TO netra_app;

GRANT SELECT, INSERT ON users TO netra_app;
GRANT UPDATE (name, password_hash, account_status, email_verified_at, last_login_at) ON users TO netra_app;

GRANT SELECT, INSERT ON auth_sessions TO netra_app;
GRANT UPDATE (revoked_at, last_used_at) ON auth_sessions TO netra_app;

GRANT SELECT, INSERT ON businesses TO netra_app;
GRANT UPDATE (business_name, business_type, business_metadata) ON businesses TO netra_app;

GRANT SELECT, INSERT ON business_memberships TO netra_app;
GRANT UPDATE (role, status) ON business_memberships TO netra_app;

GRANT SELECT, INSERT ON invitations TO netra_app;
GRANT UPDATE (status, accepted_by, accepted_at) ON invitations TO netra_app;

GRANT SELECT, INSERT ON audit_logs TO netra_app;
