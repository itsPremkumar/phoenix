import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fixtureConfig, fixtureEnvironment, verificationFrontendArtifact } from "./isolated-runtime.mjs";
import { recordFrontendArtifact, requireFreshVerificationDirectory } from "./frontend-artifact.mjs";

test("fixture discovery requires an existing dedicated verification artifact, never production output", (t) => {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : tmpdir();
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-artifact-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const invalid of [undefined, "", "dist", "dist/verify-fixture", ".next/verify-fixture", "../elsewhere", ".verification/verify-../elsewhere", "C:/outside"]) {
    assert.throws(() => verificationFrontendArtifact(root, invalid), /dedicated/);
  }
  assert.equal(existsSync(join(root, "apps")), false, "inspection must not create or start a frontend");
  assert.throws(() => verificationFrontendArtifact(root, ".verification/verify-fixture"), /Build/);
  const directory = join(root, "apps/frontend/.verification/verify-fixture");
  mkdirSync(join(directory, "assets"), { recursive: true });
  writeFileSync(join(directory, "index.html"), '<script src="/assets/app.js"></script>');
  writeFileSync(join(directory, "assets/app.js"), "console.log('fixture');");
  const receipt = recordFrontendArtifact(root, ".verification/verify-fixture", "a".repeat(64));
  assert.deepEqual(verificationFrontendArtifact(root, ".verification/verify-fixture"), {
    directory, dist: ".verification/verify-fixture", builder: "vite", buildId: receipt.buildId, sourceFingerprint: "a".repeat(64),
  });
  assert.throws(() => requireFreshVerificationDirectory(root, ".verification/verify-fixture"), /fresh/);
  assert.throws(() => recordFrontendArtifact(root, ".verification/verify-fixture", "a".repeat(64)), /EEXIST/);
  writeFileSync(join(directory, "assets/app.js"), "unverified replacement");
  assert.throws(() => verificationFrontendArtifact(root, ".verification/verify-fixture"), /bytes do not match/);
});

test("fixture provider points at the origin because the adapter appends /v1/chat/completions", () => {
  const text = fixtureConfig({ apiPort: 61148, modelPort: 61150, frontendUrl: "http://127.0.0.1:61149",
    datastore: "C:\\fixture\\datastore" });
  assert.match(text, /base_url = "http:\/\/127\.0\.0\.1:61150"/);
  assert.doesNotMatch(text, /base_url = "http:\/\/127\.0\.0\.1:61150\/v1"/);
  assert.match(text, /path = 'C:\/fixture\/datastore'/);
  assert.match(text, /\[auth\]\nenabled = true/);
  assert.match(text, /secure_cookies = false/, "plain HTTP is explicit and limited to the disposable loopback fixture");
});

test("tool fixtures grant writes only inside their own root, require approval and never enable shell", () => {
  const text = fixtureConfig({ apiPort: 61148, modelPort: 61150, frontendUrl: "http://127.0.0.1:61148",
    datastore: "C:\\fixture\\datastore", workspace: "C:\\fixture\\workspace" });
  assert.match(text, /workspace_roots = \['C:\/fixture\/workspace'\]/);
  assert.match(text, /max_auto_risk = "read_only"/);
  assert.match(text, /allow_shell = false/);
  assert.match(text, /enabled_builtins = \["fs_read", "fs_write"\]/);
  assert.match(text, /id = "fixture-secondary"/);
});

test("runtime fixtures replace inherited configuration, credentials, proxies, and public routing", () => {
  const environment = fixtureEnvironment({ PATH: "retained-path", SystemRoot: "retained-windows-root",
    PHOENIX_CONFIG: "operator-config", phoenix_config_file: "operator-config-alias",
    PHOENIX_HOME: "operator-home", PHOENIX_PLUGIN_DIR: "operator-plugins", PHOENIX_API_URL: "operator-api",
    PHOENIX_API_TOKEN: "operator-secret", OPENAI_API_KEY: "provider-secret", custom_password: "password",
    NEXT_PUBLIC_GATEWAY_URL: "https://external.invalid/api", NEXT_PUBLIC_OTHER: "external-setting",
    VITE_PHOENIX_API_URL: "https://external.invalid", VITE_PUBLIC_SETTING: "operator-setting",
    NODE_OPTIONS: "--require external", http_proxy: "http://external-proxy.invalid", NEXT_CONFIG_BUILD_OUTPUT: "standalone",
  }, { home: "fixture-home", temporary: "fixture-tmp", plugins: "fixture-plugins", configPath: "fixture-config",
    token: "fixture-token", frontendUrl: "http://127.0.0.1:9999", dist: ".verification/verify-fixture", frontendDirectory: "fixture-artifact" });
  assert.equal(environment.PATH, "retained-path");
  assert.equal(environment.SystemRoot, "retained-windows-root");
  assert.equal(environment.PHOENIX_CONFIG, "fixture-config");
  assert.equal(environment.PHOENIX_HOME, "fixture-home");
  assert.equal(environment.PHOENIX_PLUGIN_DIR, "fixture-plugins");
  assert.equal(environment.PHOENIX_FRONTEND_VERIFY_DIST, ".verification/verify-fixture");
  assert.equal(environment.PHOENIX_FRONTEND_DIR, "fixture-artifact");
  assert.equal(environment.TEMP, "fixture-tmp");
  assert.equal(environment.APPDATA, "fixture-home");
  for (const name of ["phoenix_config_file", "PHOENIX_API_TOKEN", "PHOENIX_API_URL", "OPENAI_API_KEY", "custom_password",
    "NODE_OPTIONS", "http_proxy", "NEXT_CONFIG_BUILD_OUTPUT", "NEXT_PUBLIC_OTHER", "NEXT_PUBLIC_GATEWAY_URL",
    "VITE_PHOENIX_API_URL", "VITE_PUBLIC_SETTING"]) assert.equal(environment[name], undefined, name);
  assert.doesNotMatch(JSON.stringify(environment), /operator-|provider-secret|external\.invalid|external-proxy/);
});

test("Vite verification preparation preserves the source tsconfig and existing production output", (t) => {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : tmpdir();
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-types-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const frontend = join(root, "apps/frontend");
  mkdirSync(frontend, { recursive: true });
  const base = JSON.stringify({ compilerOptions: { strict: true }, include: ["src/**/*.ts"], exclude: ["node_modules"] });
  writeFileSync(join(frontend, "tsconfig.json"), base);
  mkdirSync(join(frontend, "dist"));
  writeFileSync(join(frontend, "dist/index.html"), "operator-owned output");
  const path = requireFreshVerificationDirectory(root, ".verification/verify-fixture");
  assert.equal(path, join(frontend, ".verification/verify-fixture"));
  assert.equal(existsSync(path), false, "inspection must not create or replace artifacts");
  assert.equal(readFileSync(join(frontend, "tsconfig.json"), "utf8"), base);
  assert.equal(readFileSync(join(frontend, "dist/index.html"), "utf8"), "operator-owned output");
  mkdirSync(path, { recursive: true });
  writeFileSync(join(path, "notes.txt"), "user-edited verification output");
  assert.throws(() => requireFreshVerificationDirectory(root, ".verification/verify-fixture"), /fresh/);
  assert.equal(readFileSync(join(path, "notes.txt"), "utf8"), "user-edited verification output");
});
