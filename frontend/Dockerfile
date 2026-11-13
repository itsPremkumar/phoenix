# Vite asset export only. Context: repository root.
# For the running UI + API service, build the root Dockerfile.production instead.
# Example: docker buildx build -f frontend/Dockerfile --output type=local,dest=target/frontend-assets .
FROM node:24.21.0-alpine AS build
WORKDIR /src/frontend
RUN corepack enable && corepack prepare pnpm@11.25.0 --activate
COPY frontend/package.json frontend/pnpm-lock.yaml frontend/pnpm-workspace.yaml frontend/.npmrc ./
RUN pnpm install --frozen-lockfile
COPY frontend/ ./
COPY scripts/ /src/scripts/
RUN pnpm build

FROM scratch AS assets
COPY --from=build /src/frontend/dist /
