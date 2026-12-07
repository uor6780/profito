# syntax=docker/dockerfile:1.7
# Profito headless: the daemon + web UI, no desktop shell. Small (distroless), non-root, config and data in volumes.
#   docker build -t profito .            (CI builds linux/amd64 and linux/arm64 natively and publishes to ghcr.io)
#   docker compose up -d                 (see docker-compose.yml and docs/VPS.md)

# ---------- build ----------
FROM rust:1-bookworm AS build
WORKDIR /src
# The whole workspace is copied: Cargo reads every member's manifest, even though only the daemon is built here.
COPY . .
ENV CARGO_BUILD_JOBS=4 CARGO_TERM_COLOR=never
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p profito-server --bin profito \
 && mkdir -p /out/config /out/data \
 && cp target/release/profito /out/profito

# ---------- runtime ----------
# distroless/cc: glibc + CA certificates, no shell, no package manager. UID 65532 = "nonroot".
FROM gcr.io/distroless/cc-debian12:nonroot
LABEL org.opencontainers.image.title="Profito" \
      org.opencontainers.image.description="Open-source passive memecoin bot (paper mode by default), headless" \
      org.opencontainers.image.source="https://github.com/uor6780/profito" \
      org.opencontainers.image.licenses="Apache-2.0"
COPY --from=build /out/profito /app/profito
COPY --from=build /src/ui /app/ui
COPY --from=build /src/profito.toml /src/callers.toml /app/defaults/
# Empty, writable-by-nonroot folders: a new named volume copies this ownership on first use.
COPY --from=build --chown=65532:65532 /out/config /config
COPY --from=build --chown=65532:65532 /out/data /data
# PROFITO_BIND=0.0.0.0 is only the address INSIDE the container: publish the ports to 127.0.0.1 (docker-compose.yml does).
# The daemon still refuses any Host header that is not 127.0.0.1 / localhost.
ENV PROFITO_BIND=0.0.0.0 \
    PROFITO_PORT=8787 \
    PROFITO_DATA_DIR=/data \
    PROFITO_DEFAULTS_DIR=/app/defaults \
    RUST_LOG=info
VOLUME ["/config", "/data"]
EXPOSE 8787 8788
USER 65532:65532
WORKDIR /app
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 CMD ["/app/profito", "healthcheck"]
# Wallet passphrase: PROFITO_WALLET_PASSPHRASE_FILE (Docker secret), see docker-compose.yml. Never put it in this file.
ENTRYPOINT ["/app/profito", "--headless", "--config", "/config/profito.toml", "--ui-dir", "/app/ui"]
