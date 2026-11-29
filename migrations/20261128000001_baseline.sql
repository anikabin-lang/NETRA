-- NETRA baseline migration.
--
-- Establishes the SQLx migration history and enables extensions the planned
-- schema relies on (docs/DATABASE_SCHEMA.md). Domain tables are added by later
-- migrations alongside their modules.
--
-- citext: case-insensitive text for email addresses (users.email, invitations.email).
-- It is a trusted extension (PostgreSQL 13+), so database owners can create it.
CREATE EXTENSION IF NOT EXISTS citext;
