import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { recordFrontendArtifact, verificationFrontendDirectory } from "./frontend-artifact.mjs";
import { packageProduction, parseOptions, verifyProductionPackage, WINDOWS_LAUNCHER, UNIX_LAUNCHER } from "./package-production.mjs";

const fingerprint = "a".repeat(64);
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
  assert.ok(manifest.files.some((file) => file.path === "frontend/dist/index.html"));
  assert.ok(manifest.files.some((file) => file.path === "start.ps1"));
  assert.equal(existsSync(join(first.directory, "phoenix.toml")), false, "configuration must remain an explicit operator decision");
  assert.equal(readFileSync(join(options.root, "target/release/phoenix.exe"), "utf8"), "unit-fixture-binary");
});

test("staged package layout matches the runtime reader paths", (t) => {
  const options = fixture(t);
  const result = packageProduction(options);
  const config = join(result.directory, "config");
  // phoenix-config locator: authorities and the operator template beside the binary.
  for (const path of ["models.toml", "providers.toml", "operator/models.example.toml"]) {
    assert.equal(existsSync(join(config, path)), true, `${path} must be staged where the locator searches`);
  }
  // phoenix-models / phoenix-provider-contracts / phoenix-core: generated caches.
  for (const path of ["generated/model-catalog.json", "generated/model-pricing.json", "generated/catalog-manifest.json"]) {
    assert.equal(existsSync(join(config, path)), true, `${path} must be staged under config/generated`);
  }
  // The old flat layout is not a reader path; staging it would hide the mismatch.
  for (const path of ["model-catalog.json", "model-pricing.json", "catalog-manifest.json", "operator.toml.example"]) {
    assert.equal(existsSync(join(config, path)), false, `${path} is not consumed by any reader`);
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
  const manifest = verifyProductionPackage(result.directory);
  assert.ok(manifest.files.every((file) => !/^(?:state|workspace|phoenix\.toml)(?:\/|$)/.test(file.path)));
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
