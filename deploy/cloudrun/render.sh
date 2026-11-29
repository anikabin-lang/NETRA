#!/usr/bin/env bash
# Render service.yaml and migrate-job.yaml with your project values. LOCAL ONLY: makes no Google Cloud calls.
#
#   PROJECT_ID=... REGION=asia-south1 SERVICE_NAME=netra MODEL_BUCKET=... CLOUDSQL_INSTANCE=... \
#   PUBLIC_ORIGIN=https://netra-xxxxx.asia-south1.run.app IMAGE_TAG=v1 deploy/cloudrun/render.sh
#
# Output goes to deploy/cloudrun/out/ (git-ignored). Review it, then follow README.md to deploy.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
for v in PROJECT_ID REGION SERVICE_NAME MODEL_BUCKET CLOUDSQL_INSTANCE PUBLIC_ORIGIN IMAGE_TAG; do
  [ -n "${!v:-}" ] || { echo "error: set $v" >&2; exit 1; }
done
case "$PUBLIC_ORIGIN" in https://*) ;; *) echo "error: PUBLIC_ORIGIN must be an https:// origin" >&2; exit 1 ;; esac
export IMAGE_REPO="${REGION}-docker.pkg.dev/${PROJECT_ID}/netra"
export CLOUDSQL_CONNECTION_NAME="${PROJECT_ID}:${REGION}:${CLOUDSQL_INSTANCE}"
export RUNTIME_SERVICE_ACCOUNT="${RUNTIME_SERVICE_ACCOUNT:-netra-run@${PROJECT_ID}.iam.gserviceaccount.com}"
export MIGRATE_SERVICE_ACCOUNT="${MIGRATE_SERVICE_ACCOUNT:-netra-migrate@${PROJECT_ID}.iam.gserviceaccount.com}"
export PROJECT_ID REGION SERVICE_NAME MODEL_BUCKET PUBLIC_ORIGIN IMAGE_TAG
mkdir -p "$here/out"
for f in service.yaml migrate-job.yaml; do
  # Substitute only the known placeholders (python3: no gettext/envsubst dependency).
  python3 - "$here/$f" "$here/out/$f" <<'PY'
import os, re, sys
keys = ["SERVICE_NAME", "IMAGE_REPO", "IMAGE_TAG", "CLOUDSQL_CONNECTION_NAME", "RUNTIME_SERVICE_ACCOUNT",
        "MIGRATE_SERVICE_ACCOUNT", "MODEL_BUCKET", "PUBLIC_ORIGIN"]
text = open(sys.argv[1]).read()
for k in keys:
    text = text.replace("${" + k + "}", os.environ[k])
if re.search(r"\$\{[A-Z_]+\}", text):
    sys.exit(f"error: unrendered placeholder in {sys.argv[2]}")
open(sys.argv[2], "w").write(text)
PY
done
echo "rendered: $here/out/service.yaml $here/out/migrate-job.yaml"
