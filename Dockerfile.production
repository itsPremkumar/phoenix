# Phoenix: one Rust service serving Vite assets and /api. Context: repository root.
# This image is a build artifact, not complete runtime/security certification.
ARG NODE_VERSION=24.21.0
ARG RUST_VERSION=1.99.1

FROM node:${NODE_VERSION}-alpine AS frontend
WORKDIR /src/apps/frontend
RUN corepack enable && corepack prepare pnpm@11.25.0 --activate
COPY apps/frontend/package.json apps/frontend/pnpm-lock.yaml apps/frontend/pnpm-workspace.yaml apps/frontend/.npmrc ./
RUN pnpm install --frozen-lockfile
COPY apps/frontend/ ./
# Vite config imports the artifact helpers; they are not executed for ordinary dist builds.
COPY scripts/ /src/scripts/
RUN pnpm build

FROM rust:${RUST_VERSION}-bookworm AS builder
ARG RUST_VERSION
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev ca-certificates && rm -rf /var/lib/apt/lists/*
COPY . .
ENV CARGO_BUILD_JOBS=1
# An explicit toolchain keeps rust-toolchain.toml's moving stable alias out of this build.
RUN cargo +${RUST_VERSION} build --release --locked -p phoenix-cli --bin phoenix -j 1

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 && rm -rf /var/lib/apt/lists/*
RUN useradd --uid 10001 --create-home --shell /usr/sbin/nologin phoenix \
    && mkdir -p /var/lib/phoenix/state /var/lib/phoenix/workspace \
    && chown -R phoenix:phoenix /var/lib/phoenix
COPY --from=builder /src/target/release/phoenix /usr/local/bin/phoenix
COPY --from=frontend /src/apps/frontend/dist /opt/phoenix/frontend/dist
ENV PHOENIX_HOME=/var/lib/phoenix/state \
    PHOENIX_CONFIG=/etc/phoenix/phoenix.toml \
    PHOENIX_FRONTEND_DIR=/opt/phoenix/frontend/dist \
    RUST_LOG=phoenix=info
USER phoenix
WORKDIR /var/lib/phoenix
# Checks native runtime libraries at image-build time; no provider/database is contacted.
RUN phoenix --version
EXPOSE 8181
HEALTHCHECK --interval=30s --timeout=10s --start-period=60s --retries=3 \
    CMD phoenix service health || exit 1
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/phoenix", "serve"]
