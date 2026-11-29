# NETRA-BEC inference worker (Node + ONNX Runtime). Build context: repository root.
# The model is NOT in the image or in Git: it is mounted read-only from a private Cloud Storage bucket and
# verified against the pinned checksum (NETRA_BEC_EXPECTED_SHA256, deploy/cloudrun/models.manifest.json).
FROM node:24-bookworm-slim
WORKDIR /app
COPY ml/netra-bec-worker/package.json ml/netra-bec-worker/package-lock.json ./
# onnxruntime-node ships native binaries for every OS/arch (~290 MB); keep only this image's linux arch.
RUN npm ci --omit=dev --no-audit --no-fund \
    && arch="$(uname -m | sed -e 's/x86_64/x64/' -e 's/aarch64/arm64/')" \
    && find node_modules/onnxruntime-node/bin -mindepth 2 -maxdepth 2 -type d ! -name linux -exec rm -rf {} + \
    && find node_modules/onnxruntime-node/bin/*/linux -mindepth 1 -maxdepth 1 -type d ! -name "$arch" -exec rm -rf {} + \
    && npm cache clean --force
COPY ml/netra-bec-worker/*.mjs ./
ENV NODE_ENV=production \
    NETRA_BEC_WORKER_PORT=8788 \
    NETRA_BEC_MODEL_DIR=/models/netra-bec/0.3.2 \
    NETRA_BEC_THREADS=2 \
    NETRA_BEC_MAX_QUEUE=4
USER node
# Binds 127.0.0.1 only: reachable from the backend sidecar, never from the internet.
CMD ["node", "main.mjs"]
