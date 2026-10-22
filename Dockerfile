# Phoenix, running as a service.
#
# The image is built in two stages so the runtime image carries the binary and
# nothing else: a build image with the whole Rust toolchain, and a runtime image
# with the compiled binary and the shared libraries it needs.
#
# The container runs the *supervisor*, not the server. The supervisor owns the
# server process, restarts it when it fails, and stops it cleanly when the
# container is asked to stop. Running the server directly would mean the
# container's restart policy is the only thing keeping the agent alive, and a
# crash inside the server would take the whole container with it.

# --- the build stage --------------------------------------------------------
FROM rust:1.82-bookworm AS build

WORKDIR /src

# The dependency manifests are copied first so the dependency build is cached
# until a manifest actually changes.
COPY Cargo.toml Cargo.lock ./
COPY crates/phoenix-core/Cargo.toml crates/phoenix-core/
COPY crates/phoenix-arch-tests/Cargo.toml crates/phoenix-arch-tests/
COPY crates/phoenix-trust/Cargo.toml crates/phoenix-trust/
COPY crates/phoenix-config/Cargo.toml crates/phoenix-config/
COPY crates/phoenix-evolution/Cargo.toml crates/phoenix-evolution/
COPY crates/phoenix-extensions/Cargo.toml crates/phoenix-extensions/
COPY crates/phoenix-events/Cargo.toml crates/phoenix-events/
COPY crates/phoenix-skill-evolution/Cargo.toml crates/phoenix-skill-evolution/
COPY crates/phoenix-identity/Cargo.toml crates/phoenix-identity/
COPY crates/phoenix-security/Cargo.toml crates/phoenix-security/
COPY crates/phoenix-storage/Cargo.toml crates/phoenix-storage/
COPY crates/phoenix-observability/Cargo.toml crates/phoenix-observability/
COPY crates/phoenix-models/Cargo.toml crates/phoenix-models/
COPY crates/phoenix-memory/Cargo.toml crates/phoenix-memory/
COPY crates/phoenix-pipeline/Cargo.toml crates/phoenix-pipeline/
COPY crates/phoenix-apply-patch/Cargo.toml crates/phoenix-apply-patch/
COPY crates/phoenix-execpolicy/Cargo.toml crates/phoenix-execpolicy/
COPY crates/phoenix-unified-exec/Cargo.toml crates/phoenix-unified-exec/
COPY crates/phoenix-sandbox/Cargo.toml crates/phoenix-sandbox/
COPY crates/phoenix-tools/Cargo.toml crates/phoenix-tools/
COPY crates/phoenix-skills/Cargo.toml crates/phoenix-skills/
COPY crates/phoenix-office/Cargo.toml crates/phoenix-office/
COPY crates/phoenix-learning/Cargo.toml crates/phoenix-learning/
COPY crates/phoenix-plugins/Cargo.toml crates/phoenix-plugins/
COPY crates/phoenix-mcp/Cargo.toml crates/phoenix-mcp/
COPY crates/phoenix-hooks/Cargo.toml crates/phoenix-hooks/
COPY crates/phoenix-python/Cargo.toml crates/phoenix-python/
COPY crates/phoenix-a2a/Cargo.toml crates/phoenix-a2a/
COPY crates/phoenix-runtime/Cargo.toml crates/phoenix-runtime/
COPY crates/phoenix-agent/Cargo.toml crates/phoenix-agent/
COPY crates/phoenix-checkpoint/Cargo.toml crates/phoenix-checkpoint/
COPY crates/phoenix-orchestrator/Cargo.toml crates/phoenix-orchestrator/
COPY crates/phoenix-research/Cargo.toml crates/phoenix-research/
COPY crates/phoenix-automations/Cargo.toml crates/phoenix-automations/
COPY crates/phoenix-secrets/Cargo.toml crates/phoenix-secrets/
COPY crates/phoenix-api/Cargo.toml crates/phoenix-api/
COPY crates/phoenix-cli/Cargo.toml crates/phoenix-cli/
COPY crates/phoenix-harness/Cargo.toml crates/phoenix-harness/
COPY crates/phoenix-vitals/Cargo.toml crates/phoenix-vitals/
COPY crates/phoenix-supervisor/Cargo.toml crates/phoenix-supervisor/
COPY migrations migrations
RUN mkdir -p crates/phoenix-core/src \
    crates/phoenix-arch-tests/src \
    crates/phoenix-trust/src \
    crates/phoenix-config/src \
    crates/phoenix-evolution/src \
    crates/phoenix-extensions/src \
    crates/phoenix-events/src \
    crates/phoenix-skill-evolution/src \
    crates/phoenix-identity/src \
    crates/phoenix-security/src \
    crates/phoenix-storage/src \
    crates/phoenix-observability/src \
    crates/phoenix-models/src \
    crates/phoenix-memory/src \
    crates/phoenix-pipeline/src \
    crates/phoenix-apply-patch/src \
    crates/phoenix-execpolicy/src \
    crates/phoenix-unified-exec/src \
    crates/phoenix-sandbox/src \
    crates/phoenix-tools/src \
    crates/phoenix-skills/src \
    crates/phoenix-office/src \
    crates/phoenix-learning/src \
    crates/phoenix-plugins/src \
    crates/phoenix-mcp/src \
    crates/phoenix-hooks/src \
    crates/phoenix-python/src \
    crates/phoenix-a2a/src \
    crates/phoenix-runtime/src \
    crates/phoenix-agent/src \
    crates/phoenix-checkpoint/src \
    crates/phoenix-orchestrator/src \
    crates/phoenix-research/src \
    crates/phoenix-automations/src \
    crates/phoenix-secrets/src \
    crates/phoenix-api/src \
    crates/phoenix-cli/src \
    crates/phoenix-harness/src \
    crates/phoenix-vitals/src \
    crates/phoenix-supervisor/src \
&& echo "fn main() {}" > crates/phoenix-cli/src/main.rs \
&& for crate in crates/*/; do \
        name=$(basename "$crate"); \
        if [ "$name" != "phoenix-cli" ]; then \
            echo "fn main() {}" > "$crate/src/main.rs" 2>/dev/null || true; \
        fi; \
    done \
&& cargo build --release -p phoenix-cli \
&& rm -rf crates/*/src

COPY . .
RUN cargo build --release -p phoenix-cli \
    && strip target/release/phoenix

# --- the runtime stage ------------------------------------------------------
FROM debian:bookworm-slim AS runtime

# The sandbox needs a shell and the certificates the provider calls need the
# trust store. Nothing else is installed.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

# The service runs as its own user. The agent writes to its own state directory
# and to the workspace it was given, and nothing else.
RUN useradd --create-home --shell /usr/sbin/nologin phoenix \
    && mkdir -p /var/lib/phoenix /var/log/phoenix /workspace \
    && chown -R phoenix:phoenix /var/lib/phoenix /var/log/phoenix /workspace

COPY --from=build /src/target/release/phoenix /usr/local/bin/phoenix

ENV PHOENIX_HOME=/var/lib/phoenix \
    PHOENIX_CONFIG=/etc/phoenix/phoenix.toml \
    RUST_LOG=phoenix=info

USER phoenix
WORKDIR /workspace

# The health check asks the running server whether it is ready. The route needs
# no credential, so the container runtime can ask it without holding a secret.
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD phoenix service health || exit 1

# The supervisor is the entry point. It owns the server, restarts it when it
# fails, and stops it when the container is asked to stop. The grace period is
# long enough for the server to finish the work it has in flight.
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/phoenix", "service", "run"]
