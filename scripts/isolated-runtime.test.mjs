import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fixtureConfig, fixtureEnvironment, surrealCommandPrefix, surrealExecutableCandidates, verificationFrontendArtifact } from "./isolated-runtime.mjs";
import { recordFrontendArtifact, requireFreshVerificationDirectory } from "./packaging/frontend-artifact.mjs";

test("SurrealDB resolution uses the platform component name and command layout", () => {
  const linux = surrealExecutableCandidates({ version: "4.0.1", platform: "linux", environment: { HOME: "/home/ci" } });
  assert.equal(linux.length, 1);
  assert.match(linux[0], /\.surrealdb[\\/]components[\\/]db[\\/]4\.0\.1[\\/]surreal-db$/);
  const windows = surrealExecutableCandidates({ version: "4.0.1", platform: "win32",
    environment: { USERPROFILE: "C:\\Users\\ci", ProgramFiles: "C:\\Program Files", LOCALAPPDATA: "C:\\Users\\ci\\AppData\\Local" } });
  assert.match(windows[0], /\.surrealdb[\\/]components[\\/]db[\\/]4\.0\.1[\\/]surreal-db\.exe$/);
  assert.deepEqual(surrealExecutableCandidates({ version: "4.0.1", platform: "linux", environment: { SURREAL_CLI: "/opt/surreal" } }), ["/opt/surreal"]);
  assert.deepEqual(surrealCommandPrefix("/usr/bin/surreal-db"), []);
  assert.deepEqual(surrealCommandPrefix("C:\\bin\\SURREAL-DB.EXE"), []);
  assert.deepEqual(surrealCommandPrefix("/usr/local/bin/surreal"), ["db"]);
  assert.deepEqual(surrealCommandPrefix("C:\\bin\\surreal.exe"), ["db"]);
});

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
  const directory = join(root, "frontend/.verification/verify-fixture");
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

test("fixture provider uses its origin and an isolated external SurrealDB endpoint", () => {
  const text = fixtureConfig({ apiPort: 61148, modelPort: 61150, frontendUrl: "http://127.0.0.1:61149",
    surrealPort: 61152 });
  assert.match(text, /base_url = "http:\/\/127\.0\.0\.1:61150"/);
  assert.doesNotMatch(text, /base_url = "http:\/\/127\.0\.0\.1:61150\/v1"/);
  assert.match(text, /endpoint = "ws:\/\/127\.0\.0\.1:61152"/);
  assert.match(text, /password = "env:PHOENIX_FIXTURE_SURREAL_PASSWORD"/);
  assert.doesNotMatch(text, /\bpath\s*=|mem:\/\/|surrealkv:\/\//i);
  assert.match(text, /\[auth\]\nenabled = true/);
  assert.match(text, /secure_cookies = false/, "plain HTTP is explicit and limited to the disposable loopback fixture");
});

test("tool fixtures grant writes only inside their own root, require approval and never enable shell", () => {
  const text = fixtureConfig({ apiPort: 61148, modelPort: 61150, frontendUrl: "http://127.0.0.1:61148",
    surrealPort: 61152, workspace: "C:\\fixture\\workspace" });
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
  const frontend = join(root, "frontend");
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
