# Vite asset export only. Context: repository root.
# For the running UI + API service, build the root Dockerfile.production instead.
# Example: docker buildx build -f apps/frontend/Dockerfile --output type=local,dest=target/frontend-assets .
FROM node:24.21.0-alpine AS build
WORKDIR /src/apps/frontend
RUN corepack enable && corepack prepare pnpm@11.25.0 --activate
COPY apps/frontend/package.json apps/frontend/pnpm-lock.yaml apps/frontend/pnpm-workspace.yaml apps/frontend/.npmrc ./
RUN pnpm install --frozen-lockfile
COPY apps/frontend/ ./
COPY scripts/ /src/scripts/
RUN pnpm build

FROM scratch AS assets
COPY --from=build /src/apps/frontend/dist /
