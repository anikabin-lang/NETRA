# NETRA web (Next.js standalone). Build context: repository root. This is the Cloud Run ingress container.
#   docker build -f deploy/cloudrun/web.Dockerfile -t netra-web .
FROM node:24-bookworm-slim AS build
WORKDIR /app
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
# The /netra-api rewrite target is fixed at build time. The backend is a sidecar on the same instance's loopback.
ENV NETRA_API_URL=http://127.0.0.1:8081 \
    NETRA_WEB_STANDALONE=1 \
    NEXT_TELEMETRY_DISABLED=1
RUN npm run build

FROM node:24-bookworm-slim
WORKDIR /app
ENV NODE_ENV=production \
    NEXT_TELEMETRY_DISABLED=1 \
    NETRA_API_URL=http://127.0.0.1:8081 \
    HOSTNAME=0.0.0.0 \
    PORT=8080
COPY --from=build --chown=node:node /app/.next/standalone ./
COPY --from=build --chown=node:node /app/.next/static ./.next/static
USER node
EXPOSE 8080
# Cloud Run injects PORT into the ingress container; server.js listens on 0.0.0.0:$PORT.
CMD ["node", "server.js"]
