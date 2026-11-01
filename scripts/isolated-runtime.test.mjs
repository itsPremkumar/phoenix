import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fixtureConfig, fixtureEnvironment, prepareVerificationTypes, verificationFrontendArtifact } from "./isolated-runtime.mjs";

test("fixture discovery requires an existing dedicated verification artifact, never production output", (t) => {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : tmpdir();
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-artifact-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const invalid of [undefined, "", ".next", ".next/dev", "../elsewhere", ".next/verify-../elsewhere", "C:/outside"]) {
    assert.throws(() => verificationFrontendArtifact(root, invalid), /dedicated/);
  }
  assert.equal(existsSync(join(root, "apps")), false, "inspection must not create or start a frontend");
  assert.throws(() => verificationFrontendArtifact(root, ".next/verify-fixture"), /Build/);
  const directory = join(root, "apps/frontend/.next/verify-fixture");
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, "BUILD_ID"), "fixture-build-id\n");
  assert.deepEqual(verificationFrontendArtifact(root, ".next/verify-fixture"), {
    directory, dist: ".next/verify-fixture", buildId: "fixture-build-id",
  });
  writeFileSync(join(directory, "BUILD_ID"), "bad\nbuild-id");
  assert.throws(() => verificationFrontendArtifact(root, ".next/verify-fixture"), /Invalid/);
});

test("fixture provider points at the origin because the adapter appends /v1/chat/completions", () => {
  const text = fixtureConfig({ apiPort: 61148, modelPort: 61150, frontendUrl: "http://127.0.0.1:61149",
    datastore: "C:\\fixture\\datastore" });
  assert.match(text, /base_url = "http:\/\/127\.0\.0\.1:61150"/);
  assert.doesNotMatch(text, /base_url = "http:\/\/127\.0\.0\.1:61150\/v1"/);
  assert.match(text, /path = 'C:\/fixture\/datastore'/);
});

test("runtime fixtures replace inherited configuration, credentials, proxies, and public routing", () => {
  const environment = fixtureEnvironment({ PATH: "retained-path", SystemRoot: "retained-windows-root",
    PHOENIX_CONFIG: "operator-config", phoenix_config_file: "operator-config-alias",
    PHOENIX_HOME: "operator-home", PHOENIX_PLUGIN_DIR: "operator-plugins", PHOENIX_API_URL: "operator-api",
    PHOENIX_API_TOKEN: "operator-secret", OPENAI_API_KEY: "provider-secret", custom_password: "password",
    NEXT_PUBLIC_GATEWAY_URL: "https://external.invalid/api", NEXT_PUBLIC_OTHER: "external-setting",
    NODE_OPTIONS: "--require external", http_proxy: "http://external-proxy.invalid", NEXT_CONFIG_BUILD_OUTPUT: "standalone",
  }, { home: "fixture-home", temporary: "fixture-tmp", plugins: "fixture-plugins", configPath: "fixture-config",
    token: "fixture-token", frontendUrl: "http://127.0.0.1:9999", dist: ".next/verify-fixture" });
  assert.equal(environment.PATH, "retained-path");
  assert.equal(environment.SystemRoot, "retained-windows-root");
  assert.equal(environment.PHOENIX_CONFIG, "fixture-config");
  assert.equal(environment.PHOENIX_HOME, "fixture-home");
  assert.equal(environment.PHOENIX_PLUGIN_DIR, "fixture-plugins");
  assert.equal(environment.PHOENIX_FRONTEND_VERIFY_DIST, ".next/verify-fixture");
  assert.equal(environment.NEXT_PUBLIC_GATEWAY_URL, "/api");
  assert.equal(environment.TEMP, "fixture-tmp");
  assert.equal(environment.APPDATA, "fixture-home");
  for (const name of ["phoenix_config_file", "PHOENIX_API_TOKEN", "PHOENIX_API_URL", "OPENAI_API_KEY", "custom_password",
    "NODE_OPTIONS", "http_proxy", "NEXT_CONFIG_BUILD_OUTPUT", "NEXT_PUBLIC_OTHER"]) assert.equal(environment[name], undefined, name);
  assert.doesNotMatch(JSON.stringify(environment), /operator-|provider-secret|external\.invalid|external-proxy/);
});

test("verification type generation owns a separate config and preserves the source tsconfig", (t) => {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : tmpdir();
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-types-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const frontend = join(root, "apps/frontend");
  mkdirSync(frontend, { recursive: true });
  const base = JSON.stringify({ compilerOptions: { strict: true }, include: ["src/**/*.ts", ".next/types/**/*.ts"], exclude: ["node_modules"] });
  writeFileSync(join(frontend, "tsconfig.json"), base);
  const path = prepareVerificationTypes(root, ".next/verify-fixture");
  const configuration = JSON.parse(readFileSync(path, "utf8"));
  assert.equal(configuration.extends, "../../tsconfig.json");
  assert.equal(configuration.compilerOptions.incremental, false);
  assert.ok(configuration.include.includes("../../src/**/*.ts"));
  assert.ok(configuration.include.includes("../verify-fixture/types/**/*.ts"));
  assert.equal(configuration.include.includes("../../.next/types/**/*.ts"), false);
  assert.equal(readFileSync(join(frontend, "tsconfig.json"), "utf8"), base);
  assert.equal(prepareVerificationTypes(root, ".next/verify-fixture"), path);
  writeFileSync(path, "user-edited configuration");
  assert.throws(() => prepareVerificationTypes(root, ".next/verify-fixture"), /choose a fresh/);
  assert.equal(readFileSync(path, "utf8"), "user-edited configuration");
});
