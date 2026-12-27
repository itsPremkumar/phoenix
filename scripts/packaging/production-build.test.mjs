/** Source-contract guards for packaging. These are not Docker/runtime acceptance tests. */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { ROOT } from "../inventory/production-inventory.mjs";

const read = (path) => readFileSync(join(ROOT, path), "utf8");

/**
 * Docker-style .dockerignore matching: anchored per-segment globs, `**`
 * crossing directories, a matching parent directory excluding everything
 * below it, and the last matching rule winning (`!` re-includes).
 */
function dockerIgnored(rules, path) {
  const glob = (pattern) => {
    let source = "";
    for (let index = 0; index < pattern.length; index += 1) {
      const char = pattern[index];
      if (char === "*" && pattern[index + 1] === "*") {
        index += 1;
        if (pattern[index + 1] === "/") {
          index += 1;
          source += "(?:.*/)?";
        } else {
          source += ".*";
        }
      } else if (char === "*") source += "[^/]*";
      else if (char === "?") source += "[^/]";
      else source += char.replace(/[.+^${}()|[\]\\]/g, "\\$&");
    }
    return new RegExp(`^${source}$`);
  };
  const compiled = rules
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => {
      const negated = line.startsWith("!");
      const body = (negated ? line.slice(1) : line).replace(/\/+$/, "");
      return { negated, regex: glob(body) };
    });
  const segments = path.split("/");
  const candidates = segments.map((_, index) => segments.slice(0, index + 1).join("/"));
  let ignored = false;
  for (const rule of compiled) {
    if (candidates.some((candidate) => rule.regex.test(candidate))) ignored = !rule.negated;
  }
  return ignored;
}

test("the production image entrypoint builds the current workspace and actual CLI binary", () => {
  // The image entrypoint lives under deploy/ (build context is still the repo root).
  assert.ok(existsSync(join(ROOT, "deploy/Dockerfile.production")), "deploy/Dockerfile.production must exist");
  const production = read("deploy/Dockerfile.production");
  assert.match(read("crates/hosts/phoenix-cli/Cargo.toml"), /\[\[bin\]\]\s+name = "phoenix"/);
  assert.match(production, /--release --locked -p phoenix-cli --bin phoenix -j 1/);
  assert.match(production, /CARGO_TARGET_DIR=\/cache\/target cargo \+/);
  assert.match(production, /cp \/cache\/target\/release\/phoenix \/src\/phoenix/);
  assert.match(production, /COPY --from=builder \/src\/phoenix \/usr\/local\/bin\/phoenix/);
  assert.doesNotMatch(production, /phoenix-storage\/|target\/release\/phoenix-cli|fn main\(\)/);
  assert.match(production, /COPY scripts\/ \/src\/scripts\//);
  assert.match(production, /frontend\/bun\.lock/);
  assert.match(production, /USER phoenix/);
  assert.match(production, /ca-certificates libssl3/);
  assert.match(production, /RUN phoenix --version/);
  assert.match(production, /ENTRYPOINT \["\/usr\/local\/bin\/phoenix", "serve"\]/);
  // phoenix-security's build script compiles the vendored bubblewrap sources.
  const vendor = join(ROOT, "crates/platform/security/vendor/bubblewrap");
  for (const source of ["bubblewrap.c", "bind-mount.c", "network.c", "utils.c"]) {
    assert.ok(existsSync(join(vendor, source)), `vendored bubblewrap source missing: ${source}`);
  }
  // The reader contract: phoenix-config and phoenix-voice read these from config/
  // beside the binary - the same six files package-production.mjs stages.
  for (const authority of [
    "config/models.toml",
    "config/providers.toml",
    "config/generated/model-catalog.json",
    "config/generated/model-pricing.json",
    "config/operator/models.example.toml",
    "config/catalogs/voice_models.json",
  ]) {
    assert.ok(
      production.includes(`COPY --from=builder /src/${authority} /usr/local/bin/${authority}`),
      `runtime image must stage ${authority} beside the binary`,
    );
  }
});

test("package manager and container frontend build use the same frozen dependency policy", () => {
  const pkg = JSON.parse(read("frontend/package.json"));
  const versions = JSON.parse(read("config/versions.json"));
  assert.equal(pkg.packageManager, `bun@${versions.bun}`);
  assert.ok(pkg.scripts.verify.includes("bun run test:phoenix"), "the nested relay suite must not be omitted");
  assert.match(read("deploy/Dockerfile.frontend"), /FROM oven\/bun:\$\{BUN_VERSION\}-alpine/);
  assert.match(read("deploy/Dockerfile.production"), /oven\/bun:\$\{BUN_VERSION\}-alpine/);
  assert.match(read("deploy/Dockerfile.production"), /COPY frontend\/package\.json frontend\/bun\.lock/);
  assert.match(read("deploy/Dockerfile.production"), /WORKDIR \/src\/frontend/);
  assert.match(read("deploy/Dockerfile.production"), /bun install --frozen-lockfile/);
  // The release pipeline no longer installs dependencies: it requires the
  // pinned Bun, builds into a receipted verification artifact and lets
  // packaging verify those bytes before staging them.
  const script = read("powershell/build/build-production.ps1");
  assert.match(script, /\$LASTEXITCODE -ne 0/);
  assert.match(script, /Invoke-PhoenixCliBuild -Release:\(\$Profile -eq 'release'\) -Offline:\$Offline/);
  assert.match(script, /\$env:CARGO_TARGET_DIR = Resolve-PhoenixBuildTargetDir/);
  assert.match(read("powershell/shared/Phoenix.Build.ps1"),
    /@\('build', '-p', 'phoenix-cli', '--bin', 'phoenix', '--locked', '-j', '1'\)/);
  assert.match(script, /Invoke-PhoenixFrontendBuild -FrontendPath \(Join-Path \$root 'frontend'\)/);
  const frontend = read("powershell/shared/Phoenix.Frontend.ps1");
  assert.match(frontend, /bun install --frozen-lockfile/);
  assert.match(frontend, /bun run build/);
  assert.match(script, /PHOENIX_FRONTEND_VERIFY_DIST/);
  assert.match(script, /scripts\/packaging\/package-production\.mjs/);
  assert.match(script, /scripts\/packaging\/production-build\.test\.mjs/);
  assert.match(script, /--verify/);
  assert.doesNotMatch(script, /build:vite|target\/\$profile\/phoenix-cli|pnpm install/);
  const assets = read("deploy/Dockerfile.frontend");
  assert.match(assets, /FROM scratch AS assets/);
  assert.match(assets, /COPY --from=build \/src\/frontend\/dist \//);
  // Context is the repository root, so COPY frontend/ is the build INPUT; the
  // dist must still be produced by the build stage, not shipped as raw source.
  assert.match(assets, /RUN bun run build\n\nFROM scratch AS assets/);
  assert.doesNotMatch(assets, /\.next\/|server\.js|NEXT_CONFIG/);
});

test("the two frontend stages stay in lockstep", () => {
  // The asset-export Dockerfile and the production image's frontend stage are
  // copies; this guard fails when either drifts (they shared a real bug once:
  // neither copied config/ even though vite.config.ts reads it).
  const shared = [
    "WORKDIR /src/frontend",
    "COPY frontend/package.json frontend/bun.lock ./",
    "bun install --frozen-lockfile",
    "COPY frontend/ ./",
    "COPY scripts/ /src/scripts/",
    "COPY config/ /src/config/",
    "RUN bun run build",
  ];
  for (const file of ["deploy/Dockerfile.frontend", "deploy/Dockerfile.production"]) {
    const stage = read(file);
    let cursor = 0;
    for (const line of shared) {
      const at = stage.indexOf(line, cursor);
      assert.ok(at >= 0, `${file}: frontend stage is missing or reordered: ${line}`);
      cursor = at + line.length;
    }
  }
});

test("container context excludes nested build output, credentials and retained datastores", () => {
  // Docker reads only the context-root .dockerignore. deploy/.dockerignore was
  // inert (the old premise of this test) and is removed; the root file below is
  // the one exclusion authority.
  assert.ok(!existsSync(join(ROOT, "deploy/.dockerignore")), "deploy/.dockerignore is inert: keep only the root .dockerignore");
  const ignore = read(".dockerignore");
  for (const pattern of ["**/node_modules/", "**/target/", "**/.verification/", ".env", ".env.*", "**/.env", "**/.env.*", "**/*.surrealdb*/", "llm.yaml", "state/", "*.bak*"]) {
    assert.ok(ignore.split(/\r?\n/).includes(pattern), `missing context exclusion: ${pattern}`);
  }
});

test("the repository-root Docker context keeps secrets out and build inputs in", () => {
  // Docker only reads .dockerignore at the context root; compose and CI both
  // build from `.`, so deploy/.dockerignore alone cannot guard `COPY . .`.
  assert.ok(existsSync(join(ROOT, ".dockerignore")), "the root build context needs its own .dockerignore");
  const rules = readFileSync(join(ROOT, ".dockerignore"), "utf8").split(/\r?\n/);
  const ignored = (path) => dockerIgnored(rules, path);
  for (const excluded of [
    ".env", ".env.local", ".endpoints.env", "phoenix.toml", "operator.toml", "llm.yaml", "keys.toml",
    ".phoenix-agent-run.toml", ".phoenix/state.json", "seed/001_skills.surql", "seed/.env",
    "target/release/phoenix", "apps/downloader/target/debug/app", "frontend/node_modules/react/index.js",
    "node_modules/x", ".git/config", ".verification/receipt.json", "debug.log", "backups/phoenix.dump",
    "surreal-data/LOCK", "phoenix.surrealdb/LOCK", "history.txt", ".superpowers/ledger.md",
    ".zcode/plans/plan.md", ".zwork/state.json", "agent-workspace/notes.md", "docs/qa/ledger.md",
    "frontend/dist/index.html", "runs/e2e/trace.zip", "workspace/tmp.txt", "state/x",
    "phoenix.db", "phoenix.db-wal", "certs/server.pem",
  ]) assert.ok(ignored(excluded), `root .dockerignore must exclude ${excluded}`);
  for (const input of [
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml",
    "crates/hosts/phoenix-cli/Cargo.toml", "crates/platform/storage/phoenix-storage-schema/src/migrations.rs",
    "crates/platform/security/phoenix-security/build.rs",
    "crates/platform/security/vendor/bubblewrap/bubblewrap.c",
    "config/endpoints.json", "crates/platform/storage/phoenix-storage-schema/migrations/0001_base.surql",
    "qa/registration-waivers.json",
    "config/catalogs/themes/phoenix.json",
    "assets/icons/phoenix.ico", "assets/visualiser/chart_template.html", "powershell/runtime/tray.ps1",
    "scripts/packaging/frontend-artifact.mjs", "scripts/inventory/production-inventory.mjs",
    "frontend/package.json", "frontend/bun.lock", "frontend/src/main.tsx", "frontend/vite.config.ts",
    "deploy/Dockerfile.production", "deploy/docker-compose.yml", "phoenix.toml.example",
  ]) assert.ok(!ignored(input), `root .dockerignore must keep build input ${input}`);
});

test("local compose preserves loopback without pretending bridge publishing can reach it", () => {
  const compose = read("deploy/docker-compose.yml");
  const envTemplate = read(".env.example");
  const deployEnvPointer = read("deploy/.env.example");
  assert.match(envTemplate, /config\/providers\.toml/, "provider credential names come from the provider authority");
  assert.doesNotMatch(envTemplate, /^OPENAI_API_KEY\s*=/m, "provider names must not be copied into the env template");
  assert.doesNotMatch(envTemplate, /^OPENROUTER_API_KEY\s*=/m, "provider names must not be copied into the env template");
  assert.match(deployEnvPointer, /\.env\.example/);
  assert.doesNotMatch(deployEnvPointer, /^\s*[A-Z][A-Z0-9_]*\s*=/m, "deployment template must not repeat environment names");
  assert.match(compose, /network_mode: host/);
  assert.doesNotMatch(compose, /^\s*ports:/m);
  assert.match(compose, /dockerfile: deploy\/Dockerfile\.production/);
  assert.match(compose, /env_file:\s*\n\s*- path: \.env\s*\n\s*required: false/);
  assert.doesNotMatch(compose, /(?:OPENAI|OPENROUTER|ANTHROPIC)_API_KEY/);
  const containerEngine = read("powershell/runtime/container-engine.ps1");
  assert.doesNotMatch(containerEngine, /PHOENIX_API_KEY/, "container startup must not require one provider's credential name");
  assert.match(compose, /read_only: true/);
  assert.match(compose, /no-new-privileges:true/);
  const profile = read("deploy/phoenix.production.toml");
  const developmentTemplate = read("phoenix.toml.example");
  assert.match(profile, /\[auth\]\s+enabled = true/);
  assert.match(profile, /allow_registration = false/);
  assert.match(profile, /bind = "127\.0\.0\.1"/);
  assert.match(profile, /engine = "surreal"/);
  assert.doesNotMatch(profile, /^\s*path\s*=/m);
  for (const key of ["ENDPOINT", "USERNAME", "PASSWORD"]) {
    assert.ok(compose.split(/\r?\n/).some(line => line.trim() === `- PHOENIX_SURREAL_${key}`));
  }
  assert.match(profile, /read_only = true/);
  for (const [name, template] of [["production", profile], ["development", developmentTemplate]]) {
    assert.doesNotMatch(template, /^\s*\[llm\]\s*$/m, `${name} runtime template must not enable the legacy llm.yaml importer`);
    assert.doesNotMatch(template, /^\s*\[\[providers\]\]\s*$/m, `${name} runtime template must not duplicate provider records`);
    assert.doesNotMatch(template, /^\s*\[\[models\]\]\s*$/m, `${name} runtime template must not duplicate model records`);
    assert.doesNotMatch(template, /^\s*default_model\s*=/m, `${name} runtime template must not select a model`);
  }
});

test("engines.node agrees with the Node pin in config/versions.json", () => {
  // The Rust toolchain_pins_agree test already guards the built-in fallbacks,
  // rust-toolchain.toml, the MSRV floor and the SurrealDB pin. engines.node is
  // a hand-written range with no guard of its own, so it is checked here.
  const versions = JSON.parse(read("config/versions.json"));
  const pkg = JSON.parse(read("frontend/package.json"));
  const nodeMajor = Number(versions.node.split(".")[0]);
  const range = pkg.engines?.node ?? "";
  const match = range.match(/^>=(\d+) <(\d+)$/);
  assert.ok(match, `engines.node must be a simple >=N <M range, got "${range}"`);
  assert.equal(Number(match[1]), nodeMajor, "engines.node lower bound must match the pinned Node major");
  assert.equal(Number(match[2]), nodeMajor + 1, "engines.node upper bound must be the next major");
});
