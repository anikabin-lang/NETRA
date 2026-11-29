-- NETRA database role provisioning: per-database part.
--
-- Run as the PostgreSQL superuser, connected to the target database, by
-- scripts/db/provision.sh. Idempotent.
--
-- Table-level privileges for netra_app are NOT granted here. Each migration
-- grants exactly what its tables need.

\set ON_ERROR_STOP on

SELECT current_database() AS db \gset

-- Only the two NETRA roles (and the superuser) may connect.
REVOKE CONNECT, TEMPORARY ON DATABASE :"db" FROM PUBLIC;
GRANT CONNECT ON DATABASE :"db" TO netra_migrator, netra_app;
-- CREATE on the database lets the migrator create trusted extensions (citext).
GRANT CREATE ON DATABASE :"db" TO netra_migrator;

-- Schema: the migrator creates objects; the app may only use them.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE, CREATE ON SCHEMA public TO netra_migrator;
GRANT USAGE ON SCHEMA public TO netra_app;
REVOKE CREATE ON SCHEMA public FROM netra_app;

-- Functions are executable by PUBLIC by default; new ones must be granted explicitly.
ALTER DEFAULT PRIVILEGES FOR ROLE netra_migrator IN SCHEMA public REVOKE EXECUTE ON FUNCTIONS FROM PUBLIC;

-- Migration history written before role separation (Day 1) was created by the
-- superuser. Hand it to the migrator so it can keep recording migrations.
ALTER TABLE IF EXISTS public._sqlx_migrations OWNER TO netra_migrator;

-- Any application table must be owned by the migrator, never by netra_app.
SELECT format('ALTER TABLE public.%I OWNER TO netra_migrator', tablename)
FROM pg_tables
WHERE schemaname = 'public' AND tableowner = 'netra_app' \gexec
