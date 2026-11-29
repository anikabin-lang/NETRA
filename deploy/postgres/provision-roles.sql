-- NETRA database role provisioning: cluster-wide part.
--
-- Run as the PostgreSQL superuser by scripts/db/provision.sh (never by the app).
-- It is idempotent: re-running it re-applies role attributes and resets passwords.
--
--   netra_migrator  owns the schema and runs SQLx migrations. Not a superuser.
--   netra_app       runtime role for the backend. Not a superuser, no BYPASSRLS,
--                   no CREATEDB/CREATEROLE, owns nothing. It gets only the
--                   table privileges each migration grants explicitly.
--
-- Passwords are read from the environment with \getenv, so they never appear on
-- a command line. The script refuses to run when they are missing.

\set ON_ERROR_STOP on
\getenv migrator_password NETRA_MIGRATOR_DB_PASSWORD
\getenv app_password NETRA_APP_DB_PASSWORD
\getenv test_db_name NETRA_TEST_DB_NAME

SELECT format(
  'CREATE ROLE netra_migrator LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD %L',
  :'migrator_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'netra_migrator') \gexec

SELECT format(
  'CREATE ROLE netra_app LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOINHERIT PASSWORD %L',
  :'app_password')
WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'netra_app') \gexec

-- Re-assert attributes and passwords on every run (repairs drift).
ALTER ROLE netra_migrator WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD :'migrator_password';
ALTER ROLE netra_app WITH LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOINHERIT PASSWORD :'app_password';

-- The app role must never be a member of a privileged role.
SELECT format('REVOKE %I FROM netra_app', r.rolname)
FROM pg_auth_members m
JOIN pg_roles r ON r.oid = m.roleid
WHERE m.member = (SELECT oid FROM pg_roles WHERE rolname = 'netra_app') \gexec

-- Separate database for automated tests, so tests never touch development data.
SELECT format('CREATE DATABASE %I', :'test_db_name')
WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = :'test_db_name') \gexec
