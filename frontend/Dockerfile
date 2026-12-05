# Vite asset export only. Context: repository root.
# For the running UI + API service, build the root Dockerfile.production instead.
# Example: docker buildx build -f frontend/Dockerfile --output type=local,dest=target/frontend-assets .
FROM oven/bun:1.4.4-alpine AS build
WORKDIR /src/frontend
COPY frontend/package.json frontend/bun.lock ./
RUN bun install --frozen-lockfile
COPY frontend/ ./
COPY scripts/ /src/scripts/
RUN bun run build

FROM scratch AS assets
COPY --from=build /src/frontend/dist /
