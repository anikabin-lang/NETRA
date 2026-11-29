#!/usr/bin/env bash
# Provision NETRA's PostgreSQL roles (netra_migrator, netra_app) and the test
# database inside the local Docker Compose PostgreSQL. Idempotent. Never prints
# passwords.
#
# Usage (from anywhere in the repo):  scripts/db/provision.sh
#
# Reads from .env: NETRA_MIGRATOR_DB_PASSWORD, NETRA_APP_DB_PASSWORD,
#                  NETRA_DB_NAME (default netra), NETRA_TEST_DB_NAME (default netra_test)
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

read_env() {
  # Print the value of KEY from .env without evaluating the file as shell code.
  local key="$1"
  [ -f .env ] || return 0
  sed -n "s/^${key}=//p" .env | tail -n 1
}

NETRA_MIGRATOR_DB_PASSWORD="${NETRA_MIGRATOR_DB_PASSWORD:-$(read_env NETRA_MIGRATOR_DB_PASSWORD)}"
NETRA_APP_DB_PASSWORD="${NETRA_APP_DB_PASSWORD:-$(read_env NETRA_APP_DB_PASSWORD)}"
NETRA_DB_NAME="${NETRA_DB_NAME:-$(read_env NETRA_DB_NAME)}"
NETRA_TEST_DB_NAME="${NETRA_TEST_DB_NAME:-$(read_env NETRA_TEST_DB_NAME)}"
NETRA_DB_NAME="${NETRA_DB_NAME:-netra}"
NETRA_TEST_DB_NAME="${NETRA_TEST_DB_NAME:-netra_test}"
export NETRA_MIGRATOR_DB_PASSWORD NETRA_APP_DB_PASSWORD NETRA_TEST_DB_NAME

for var in NETRA_MIGRATOR_DB_PASSWORD NETRA_APP_DB_PASSWORD; do
  value="${!var}"
  if [ -z "$value" ] || [[ "$value" == replace-with-* ]]; then
    echo "error: set $var in .env (see .env.example)" >&2
    exit 1
  fi
  if [ "${#value}" -lt 16 ]; then
    echo "error: $var must be at least 16 characters" >&2
    exit 1
  fi
done
if [ "$NETRA_MIGRATOR_DB_PASSWORD" = "$NETRA_APP_DB_PASSWORD" ]; then
  echo "error: NETRA_MIGRATOR_DB_PASSWORD and NETRA_APP_DB_PASSWORD must differ" >&2
  exit 1
fi

psql_as_superuser() {
  # Connects over the container's local socket as the image superuser.
  local db="$1" file="$2"
  docker compose exec -T \
    -e NETRA_MIGRATOR_DB_PASSWORD -e NETRA_APP_DB_PASSWORD -e NETRA_TEST_DB_NAME \
    postgres sh -c 'psql -X -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$1"' _ "$db" < "$file"
}

echo "Provisioning roles..."
psql_as_superuser "$NETRA_DB_NAME" deploy/postgres/provision-roles.sql
for db in "$NETRA_DB_NAME" "$NETRA_TEST_DB_NAME"; do
  echo "Applying grants on database '$db'..."
  psql_as_superuser "$db" deploy/postgres/provision-database.sql
done
echo "Done. Roles: netra_migrator (migrations), netra_app (runtime)."
