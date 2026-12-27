import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative, sep } from "node:path";
import test from "node:test";
import { recordFrontendArtifact, verificationFrontendDirectory } from "./frontend-artifact.mjs";
import { parseToml } from "../model-config/generate-model-config.mjs";
import { packageProduction, parseOptions, verifyProductionPackage, WINDOWS_LAUNCHER, UNIX_LAUNCHER } from "./package-production.mjs";
import { ROOT } from "../inventory/production-inventory.mjs";

const fingerprint = "a".repeat(64);

/** Rust sources that open a runtime file; their string literals are the reader contract. */
const READER_SOURCES = [
  "crates/kernel/phoenix-config/src/model_config/locator.rs",
  "crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs",
  "crates/plugins/models/phoenix-models/src/model_catalog/transports.rs",
  "crates/kernel/phoenix-core/src/cost.rs",
  "crates/plugins/tools/phoenix-voice/src/lib.rs",
];

function readerPaths() {
  const paths = new Set();
  for (const source of READER_SOURCES) {
    const text = readFileSync(join(ROOT, source), "utf8");
    for (const match of text.matchAll(/"([^"\n]+\.(?:toml|json))"/g)) paths.add(match[1]);
  }
  return [...paths];
}

function walk(directory, base = directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const target = join(directory, entry.name);
    return entry.isDirectory() ? walk(target, base) : [relative(base, target).split(sep).join("/")];
  });
}

function fixture(t) {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : join(tmpdir(), "opencode");
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-package-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const frontendDist = ".verification/verify-package";
  const frontend = verificationFrontendDirectory(root, frontendDist);
  mkdirSync(join(frontend, "assets"), { recursive: true });
  writeFileSync(join(frontend, "index.html"), '<script src="/assets/app.js"></script>');
  writeFileSync(join(frontend, "assets/app.js"), "console.log('unit fixture');");
  recordFrontendArtifact(root, frontendDist, fingerprint);
  mkdirSync(join(root, "target", "release"), { recursive: true });
  // Fake bytes test packaging/integrity only, never executable/runtime acceptance.
  writeFileSync(join(root, "target", "release", "phoenix.exe"), "unit-fixture-binary");
  mkdirSync(join(root, "config"));
  writeFileSync(join(root, "config", "phoenix.production.toml"), '[auth]\nenabled = true\n');
  // Wave-3 runtime-editable authorities that packaging stages into every package.
  mkdirSync(join(root, "config", "generated"), { recursive: true });
  mkdirSync(join(root, "config", "operator"), { recursive: true });
  mkdirSync(join(root, "config", "catalogs"), { recursive: true });
  writeFileSync(join(root, "config", "models.toml"), "[models]\n");
  writeFileSync(join(root, "config", "providers.toml"), "[providers]\n");
  writeFileSync(join(root, "config", "generated", "model-catalog.json"), "{}");
  writeFileSync(join(root, "config", "generated", "model-pricing.json"), "{}");
  writeFileSync(join(root, "config", "generated", "catalog-manifest.json"), "{}");
  writeFileSync(join(root, "config", "operator", "models.example.toml"), "[models]\n");
  writeFileSync(join(root, "config", "catalogs", "voice_models.json"), "{}");
  mkdirSync(join(root, "docs", "implementation"), { recursive: true });
  writeFileSync(join(root, "docs", "implementation", "PRODUCTION_PACKAGING.md"), "Fixture instructions.");
  writeFileSync(join(root, ".env.example"), "OPENAI_API_KEY=\n");
  const inspect = () => ({ verification_input_fingerprint: fingerprint, source_state: { head: "fixture-head", dirty_paths: [" M fixture-source"] } });
  return { root, frontendDist, profile: "release", platform: "win32", inspect, outputRoot: join(root, "packages") };
}

test("packaging rejects unknown, duplicate, incomplete and invalid options", () => {
  for (const args of [["--profile", "other"], ["--profile"], ["--unknown", "x"], ["--profile", "release", "--profile", "debug"], []]) {
    assert.throws(() => parseOptions(args));
  }
  assert.equal(parseOptions(["--profile", "release", "--frontend-dist", ".verification/verify-package"]).profile, "release");
});

test("each package has verified assets, the real binary name, launchers and honest provenance", (t) => {
  const options = fixture(t);
  const first = packageProduction(options);
  const second = packageProduction(options);
  assert.notEqual(first.directory, second.directory);
  const manifest = verifyProductionPackage(first.directory);
  assert.equal(manifest.production_ready, false);
  assert.equal(manifest.source_commit, "fixture-head");
  assert.deepEqual(manifest.dirty_paths, [" M fixture-source"]);
  assert.ok(manifest.files.some((file) => file.path === "phoenix.exe"));
  assert.ok(manifest.files.some((file) => file.path === ".env.example"));
  assert.equal(readFileSync(join(first.directory, ".env.example"), "utf8"), readFileSync(join(options.root, ".env.example"), "utf8"));
  assert.equal(existsSync(join(first.directory, ".env")), false, "only the empty-value template may be packaged");
  assert.ok(manifest.files.some((file) => file.path === "frontend/dist/index.html"));
  assert.ok(manifest.files.some((file) => file.path === "start.ps1"));
  assert.equal(existsSync(join(first.directory, "phoenix.toml")), false, "configuration must remain an explicit operator decision");
  assert.equal(readFileSync(join(options.root, "target/release/phoenix.exe"), "utf8"), "unit-fixture-binary");
});

test("packaging honours an explicit Cargo target directory", (t) => {
  const options = fixture(t);
  const cargoTarget = join(options.root, "cargo-target");
  mkdirSync(join(cargoTarget, "release"), { recursive: true });
  writeFileSync(join(cargoTarget, "release", "phoenix.exe"), "unit-fixture-binary");
  const result = packageProduction({ ...options, targetDir: cargoTarget });
  assert.ok(existsSync(join(result.directory, "phoenix.exe")));
});

test("installer layout is exactly the runtime allowlist and never development material", (t) => {
  const options = fixture(t);
  const result = packageProduction(options);
  const files = walk(result.directory).sort();
  // §6 runtime material: binary, verified frontend, config authorities and
  // generated caches at reader paths, operator example, launcher, manifest.
  assert.deepEqual(files, [
    "README.md",
    "build-manifest.json",
    ".env.example",
    "config/catalogs/voice_models.json",
    "config/generated/model-catalog.json",
    "config/generated/model-pricing.json",
    "config/models.toml",
    "config/operator/models.example.toml",
    "config/providers.toml",
    "frontend/artifact.json",
    "frontend/dist/assets/app.js",
    "frontend/dist/index.html",
    "phoenix.exe",
    "phoenix.toml.example",
    "start.ps1",
  ].sort());
  // §4 development-only material: not one entry may appear anywhere in the tree.
  for (const banned of ["target", "tests", "seed", "node_modules", "qa", "docs", ".verification", ".git", "benches", "examples"]) {
    assert.equal(
      files.some((file) => file === banned || file.startsWith(`${banned}/`)),
      false,
      `development-only material leaked into the installer: ${banned}`,
    );
  }
  // The manifest inventories every shipped byte except itself.
  const manifest = verifyProductionPackage(result.directory);
  assert.deepEqual(manifest.files.map((file) => file.path).sort(), files.filter((file) => file !== "build-manifest.json"));
});

test("staged package layout matches the runtime reader paths", (t) => {
  const options = fixture(t);
  const result = packageProduction(options);
  const config = join(result.directory, "config");
  const readers = readerPaths();
  const staged = walk(config).sort();
  assert.deepEqual(staged, [
    "catalogs/voice_models.json",
    "generated/model-catalog.json",
    "generated/model-pricing.json",
    "models.toml",
    "operator/models.example.toml",
    "providers.toml",
  ]);
  for (const path of staged) {
    const shipped = `config/${path}`;
    // locator.rs names the authorities by file name; the cache readers name the
    // full repo-relative path. Either form proves a reader opens the file.
    assert.ok(
      readers.some((reader) => shipped === reader || shipped.endsWith(`/${reader}`)),
      `${shipped} must be staged where a reader searches (readers: ${readers.join(", ")})`,
    );
  }
  // The old flat layout and build-only provenance are not reader paths;
  // staging them would hide the mismatch.
  for (const path of ["model-catalog.json", "model-pricing.json", "catalog-manifest.json", "operator.toml.example", "generated/catalog-manifest.json"]) {
    assert.equal(existsSync(join(config, path)), false, `${path} is not consumed by any reader`);
  }
});

test("the shipped example and production profile parse and stay within the Config schema", () => {
  const source = readFileSync(join(ROOT, "crates/kernel/phoenix-config/src/lib.rs"), "utf8");
  const start = source.indexOf("pub struct Config {");
  assert.ok(start >= 0, "Config struct not found");
  const end = source.indexOf("\n}", start);
  const fields = new Set([...source.slice(start, end).matchAll(/pub (\w+):/g)].map((match) => match[1]));
  const documents = {};
  for (const path of ["phoenix.toml.example", "deploy/phoenix.production.toml"]) {
    documents[path] = parseToml(readFileSync(join(ROOT, path), "utf8"), path);
    for (const key of Object.keys(documents[path])) {
      assert.ok(fields.has(key), `${path}: [${key}] is not a field of Config`);
    }
  }
  assert.equal(Object.hasOwn(documents["phoenix.toml.example"], "default_model"), false);
  assert.equal(Object.hasOwn(documents["deploy/phoenix.production.toml"], "default_model"), false);
  assert.equal(documents["phoenix.toml.example"].database.engine, "surreal");
  assert.equal(documents["deploy/phoenix.production.toml"].auth.enabled, true);
  assert.equal(documents["deploy/phoenix.production.toml"].server.bind, "127.0.0.1");
  assert.equal(documents["deploy/phoenix.production.toml"].database.engine, "surreal");
});

test("the shipped README exists and documents every staged path", () => {
  // packageProduction copies this file into every package as README.md; a
  // missing source would fail a real packaging run (the fixture cannot hide it).
  const path = join(ROOT, "docs/implementation/PRODUCTION_PACKAGING.md");
  assert.ok(existsSync(path), "docs/implementation/PRODUCTION_PACKAGING.md must exist");
  const readme = readFileSync(path, "utf8");
  for (const staged of [
    ".env.example", "config/models.toml", "config/providers.toml", "config/operator/models.example.toml",
    "config/generated/model-catalog.json", "config/generated/model-pricing.json",
    "config/catalogs/voice_models.json", "start.ps1", "start.sh", "build-manifest.json",
  ]) {
    assert.ok(readme.includes(staged), `README must document the staged path ${staged}`);
  }
});

test("templates document every runtime-config environment name", () => {
  const names = [
    "PHOENIX_DEFAULT_MODEL", "PHOENIX_ENABLE_PLUGINS", "PHOENIX_DISABLE_PLUGINS",
    "PHOENIX_HOME", "PHOENIX_MODELS_CONFIG_FILE", "PHOENIX_PROVIDERS_CONFIG_FILE", "PHOENIX_OPERATOR_CONFIG_FILE",
  ];
  for (const path of ["phoenix.toml.example", "deploy/phoenix.production.toml"]) {
    const text = readFileSync(join(ROOT, path), "utf8");
    for (const name of names) assert.ok(text.includes(name), `${path} must document ${name}`);
    for (const section of ["config/models.toml", "config/providers.toml", "operator.toml"]) {
      assert.ok(text.includes(section), `${path} must point at ${section}`);
    }
  }
});

test("runtime templates inherit canonical ports and SurrealDB identity defaults", () => {
  for (const path of ["phoenix.toml.example", "deploy/phoenix.production.toml"]) {
    const text = readFileSync(join(ROOT, path), "utf8");
    const document = parseToml(text, path);
    assert.equal(Object.hasOwn(document.server, "port"), false, `${path} must inherit the port authority`);
    assert.equal(Object.hasOwn(document.database.surreal ?? {}, "endpoint"), false, `${path} must inherit the endpoint authority`);
    assert.equal(Object.hasOwn(document.database.surreal ?? {}, "namespace"), false, `${path} must inherit the database namespace default`);
    assert.equal(Object.hasOwn(document.database.surreal ?? {}, "database"), false, `${path} must inherit the database name default`);
    assert.doesNotMatch(text, /ws:\/\/127\.0\.0\.1:8000/, `${path} must not copy the local endpoint value`);
    assert.doesNotMatch(text, /^\s*username\s*=\s*"root"\s*$/m, `${path} must not prescribe a database user`);
  }
});

test("stale source and ordinary production dist cannot be adopted as verified builds", (t) => {
  const options = fixture(t);
  assert.throws(() => packageProduction({ ...options, frontendDist: "dist" }), /dedicated/);
  assert.throws(() => packageProduction({ ...options, inspect: () => ({ verification_input_fingerprint: "b".repeat(64) }) }), /changed since/);
  assert.equal(existsSync(options.outputRoot), false);
});

test("modified, missing or extra package files fail integrity without being repaired", (t) => {
  const options = fixture(t);
  const result = packageProduction(options);
  const binary = join(result.directory, "phoenix.exe");
  writeFileSync(binary, "changed-binary");
  assert.throws(() => verifyProductionPackage(result.directory), /bytes do not match/);
  assert.equal(readFileSync(binary, "utf8"), "changed-binary");
  writeFileSync(binary, "unit-fixture-binary");
  writeFileSync(join(result.directory, "unexpected.txt"), "extra");
  assert.throws(() => verifyProductionPackage(result.directory), /bytes do not match/);
  rmSync(join(result.directory, "unexpected.txt"));
  rmSync(binary);
  assert.throws(() => verifyProductionPackage(result.directory), /bytes do not match/);
});

test("integrity checks do not inventory live state, workspace files or operator credentials", (t) => {
  const options = fixture(t);
  const result = packageProduction(options);
  mkdirSync(join(result.directory, "state"));
  mkdirSync(join(result.directory, "workspace"));
  writeFileSync(join(result.directory, "state", "datastore.bin"), "operator-owned-state");
  writeFileSync(join(result.directory, "workspace", "work.txt"), "operator-owned-work");
  writeFileSync(join(result.directory, "phoenix.toml"), "operator-owned-configuration");
  writeFileSync(join(result.directory, ".env"), "OPENAI_API_KEY=operator-owned-secret");
  const manifest = verifyProductionPackage(result.directory);
  assert.ok(manifest.files.every((file) => !/^(?:state|workspace|phoenix\.toml|\.env)(?:\/|$)/.test(file.path)));
  assert.equal(readFileSync(join(result.directory, "state", "datastore.bin"), "utf8"), "operator-owned-state");
});

test("changing a packaging-only input cannot bypass the source fingerprint guard", (t) => {
  const options = fixture(t);
  let calls = 0;
  assert.throws(() => packageProduction({ ...options, inspect: () => {
    if (++calls === 2) writeFileSync(join(options.root, "config", "phoenix.production.toml"), "changed during packaging");
    return options.inspect();
  } }), /changed while packaging/);
});

test("source changes during packaging cannot earn a completed manifest", (t) => {
  const options = fixture(t);
  let calls = 0;
  assert.throws(() => packageProduction({ ...options, inspect: () => ({ source_state: { head: "fixture-head" },
    verification_input_fingerprint: calls++ === 0 ? fingerprint : "b".repeat(64) }) }), /changed while packaging/);
});

test("launchers use this package's absolute assets/config and do not discover or kill global processes", () => {
  for (const source of [WINDOWS_LAUNCHER, UNIX_LAUNCHER]) {
    assert.match(source, /PHOENIX_CONFIG/);
    assert.match(source, /PHOENIX_FRONTEND_DIR/);
    assert.match(source, /frontend\/dist/);
    assert.doesNotMatch(source, /Get-Process|Stop-Process|taskkill|pkill|phoenix-cli/);
  }
  assert.match(WINDOWS_LAUNCHER, /\$LASTEXITCODE/);
  assert.match(UNIX_LAUNCHER, /exec "\$here\/phoenix" serve/);
});
