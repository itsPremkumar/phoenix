# Vite asset export only. Context: repository root.
# For the running UI + API service, build the root Dockerfile.production instead.
# Example: docker buildx build --build-arg BUN_VERSION=<config/versions.json bun> -f frontend/Dockerfile --output type=local,dest=target/frontend-assets .
# BUN_VERSION has no default: config/versions.json is the only pin and callers
# pass it in, so the image tag cannot drift from the repository toolchain.
ARG BUN_VERSION
FROM oven/bun:${BUN_VERSION}-alpine AS build
WORKDIR /src/frontend
COPY frontend/package.json frontend/bun.lock ./
RUN bun install --frozen-lockfile
COPY frontend/ ./
COPY scripts/ /src/scripts/
# vite.config.ts reads the endpoint authority from the repository config.
COPY config/ /src/config/
RUN bun run build

FROM scratch AS assets
COPY --from=build /src/frontend/dist /
