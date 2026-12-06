/** Source-contract guards for packaging. These are not Docker/runtime acceptance tests. */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { ROOT } from "./production-inventory.mjs";

const read = (path) => readFileSync(join(ROOT, path), "utf8");

test("the production image entrypoint builds the current workspace and actual CLI binary", () => {
  // The image entrypoint lives under deploy/ (build context is still the repo root).
  assert.ok(existsSync(join(ROOT, "deploy/Dockerfile.production")), "deploy/Dockerfile.production must exist");
  const production = read("deploy/Dockerfile.production");
  assert.match(read("crates/hosts/phoenix-cli/Cargo.toml"), /\[\[bin\]\]\s+name = "phoenix"/);
  assert.match(production, /--release --locked -p phoenix-cli --bin phoenix -j 1/);
  assert.match(production, /target\/release\/phoenix \/usr\/local\/bin\/phoenix/);
  assert.doesNotMatch(production, /phoenix-storage\/|target\/release\/phoenix-cli|fn main\(\)/);
  assert.match(production, /COPY scripts\/ \/src\/scripts\//);
  assert.match(production, /frontend\/bun\.lock/);
  assert.match(production, /USER phoenix/);
  assert.match(production, /ca-certificates libssl3/);
  assert.match(production, /RUN phoenix --version/);
  assert.match(production, /ENTRYPOINT \["\/usr\/local\/bin\/phoenix", "serve"\]/);
});

test("package manager and container frontend build use the same frozen dependency policy", () => {
  const pkg = JSON.parse(read("frontend/package.json"));
  assert.equal(pkg.packageManager, "bun@1.4.4");
  assert.ok(pkg.scripts.verify.includes("bun run test:phoenix"), "the nested relay suite must not be omitted");
  assert.match(read("deploy/Dockerfile.production"), /oven\/bun:\$\{BUN_VERSION\}-alpine/);
  assert.match(read("deploy/Dockerfile.production"), /COPY frontend\/package\.json frontend\/bun\.lock/);
  assert.match(read("deploy/Dockerfile.production"), /WORKDIR \/src\/frontend/);
  assert.match(read("deploy/Dockerfile.production"), /bun install --frozen-lockfile/);
  // The release pipeline no longer installs dependencies: it requires the
  // pinned Bun, builds into a receipted verification artifact and lets
  // packaging verify those bytes before staging them.
  const script = read("powershell/build/build-production.ps1");
  assert.match(script, /\$LASTEXITCODE -ne 0/);
  assert.match(script, /@\('build', '-p', 'phoenix-cli'\)/);
  assert.match(script, /bun --cwd frontend run build/);
  assert.match(script, /PHOENIX_FRONTEND_VERIFY_DIST/);
  assert.match(script, /scripts\/package-production\.mjs/);
  assert.match(script, /scripts\/production-build\.test\.mjs/);
  assert.match(script, /--verify/);
  assert.doesNotMatch(script, /build:vite|target\/\$profile\/phoenix-cli|pnpm install/);
  const assets = read("frontend/Dockerfile");
  assert.match(assets, /FROM scratch AS assets/);
  assert.match(assets, /COPY --from=build \/src\/frontend\/dist \//);
  // Context is the repository root, so COPY frontend/ is the build INPUT; the
  // dist must still be produced by the build stage, not shipped as raw source.
  assert.match(assets, /RUN bun run build\n\nFROM scratch AS assets/);
  assert.doesNotMatch(assets, /\.next\/|server\.js|NEXT_CONFIG/);
});

test("container context excludes nested build output, credentials and retained datastores", () => {
  const ignore = read("deploy/.dockerignore");
  for (const pattern of ["**/node_modules/", "**/target/", "**/.verification/", ".env", ".env.*", "**/.env", "**/.env.*", "**/*.surrealdb*/", "llm.yaml", "state/", "*.bak*"]) {
    assert.ok(ignore.split(/\r?\n/).includes(pattern), `missing context exclusion: ${pattern}`);
  }
});

test("local compose preserves loopback without pretending bridge publishing can reach it", () => {
  const compose = read("deploy/docker-compose.yml");
  assert.match(compose, /network_mode: host/);
  assert.doesNotMatch(compose, /^\s*ports:/m);
  assert.match(compose, /dockerfile: deploy\/Dockerfile\.production/);
  assert.match(compose, /PHOENIX_API_KEY=\$\{PHOENIX_API_KEY:\?/);
  assert.match(compose, /read_only: true/);
  assert.match(compose, /no-new-privileges:true/);
  const profile = read("deploy/phoenix.production.toml");
  assert.match(profile, /\[auth\]\s+enabled = true/);
  assert.match(profile, /allow_registration = false/);
  assert.match(profile, /bind = "127\.0\.0\.1"/);
  assert.match(profile, /engine = "surreal"/);
  assert.match(profile, /read_only = true/);
  assert.match(profile, /api_key = "env:PHOENIX_API_KEY"/);
});
