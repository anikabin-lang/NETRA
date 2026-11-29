# NETRA backend (Rust/Axum). Build context: repository root.
#   docker build -f deploy/cloudrun/backend.Dockerfile -t netra-backend .
# Cloud Run requires linux/amd64 images: build with --platform linux/amd64 (or in Cloud Build).
# No rust:1.100.1 image is published; rustup in this image installs the exact 1.100.1 pinned by rust-toolchain.toml.
FROM rust:1.100-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates crates
COPY migrations migrations
# Migrations are embedded at compile time (sqlx::migrate!); no database is needed to build.
RUN cargo build --release --locked -p netra-server && strip target/release/netra-server

# Distroless: no shell or package manager; runs as a non-root user. rustls is used, so no OpenSSL is needed.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/netra-server /usr/local/bin/netra-server
ENV NETRA_ENV=production \
    NETRA_BIND_ADDR=127.0.0.1:8081 \
    NETRA_LOG_FORMAT=json \
    NETRA_RUN_MIGRATIONS=false
USER nonroot
ENTRYPOINT ["/usr/local/bin/netra-server"]
