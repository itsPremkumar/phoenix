import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Per-bot plugins settings: `GET`/`PUT /api/bots/{name}/settings/plugins` and
 * the panel that renders them.
 *
 * The pin that matters most is the tri-state: a plugin list the Gateway did
 * not report is "not reported" on every row, never "enabled" and never a
 * silent "disabled". A save is a replacement of the stored list and happens
 * only when the draft really differs.
 */

const compile = (name) =>
  ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

function load(http = { get: async () => ({}), send: async () => ({}) }) {
  const exports = {};
  new Function("exports", "require", "module", compile("bot-tools-settings"))(
    exports,
    (dependency) => {
      if (dependency === "./http") return http;
      if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
    { exports },
  );
  return exports;
}

function recording() {
  const calls = [];
  return {
    calls,
    get: async (...args) => {
      calls.push({ kind: "get", args });
      return {};
    },
    send: async (...args) => {
      calls.push({ kind: "send", args });
      return {};
    },
  };
}

const panel = readFileSync(new URL("../../src/components/bots/settings/PluginsPanel.tsx", import.meta.url), "utf8");
const client = readFileSync(new URL("../../src/lib/bot-tools-settings.ts", import.meta.url), "utf8");

// ── The parser ────────────────────────────────────────────────────────────

test("the parser maps the documented plugins envelope", () => {
  const parsed = load().normalizePluginsSettings({
    section: "plugins",
    value: { enabled: ["browser", "memory"] },
    version: 3,
    updated_at: "2026-12-01T00:00:00Z",
  });
  assert.equal(parsed.section, "plugins");
  assert.deepEqual(parsed.value.enabled, ["browser", "memory"]);
  assert.equal(parsed.version, 3);
  assert.equal(parsed.updated_at, "2026-12-01T00:00:00Z");
});

test("an absent plugin list is null, never []", () => {
  const mod = load();
  assert.equal(mod.normalizePluginsSettings({ value: {} }).value.enabled, null);
  assert.equal(mod.normalizePluginsSettings(null).value.enabled, null);
  // A scalar is not a one-item list.
  assert.equal(mod.normalizePluginsSettings({ value: { enabled: "browser" } }).value.enabled, null);
});

test("a sent-empty plugin list stays distinct from an absent one", () => {
  const mod = load();
  assert.deepEqual(mod.normalizePluginsSettings({ value: { enabled: [] } }).value.enabled, []);
});

test("the parser tolerates a JSON-string value, alternate keys and a data wrapper", () => {
  const mod = load();
  assert.deepEqual(mod.normalizePluginsSettings({ value: '{"enabled":["browser"]}' }).value.enabled, ["browser"]);
  assert.deepEqual(mod.normalizePluginsSettings({ value: { plugins: ["memory"] } }).value.enabled, ["memory"]);
  const wrapped = mod.normalizePluginsSettings({ data: { value: { enabled: ["browser"] }, version: "2" } });
  assert.deepEqual(wrapped.value.enabled, ["browser"]);
  assert.equal(wrapped.version, 2);
});

test("no default plugin list is invented", () => {
  assert.doesNotMatch(client, /enabled\s*(?:\?\?|\|\|)\s*\[\s*\]/);
  assert.equal(load().normalizePluginsSettings({ value: {} }).value.enabled, null);
});

// ── The routes ────────────────────────────────────────────────────────────

test("fetchPluginsSettings reads the per-bot route with an encoded name", async () => {
  const http = recording();
  await load(http).fetchPluginsSettings("a/b");
  assert.equal(http.calls.length, 1);
  assert.equal(http.calls[0].kind, "get");
  assert.equal(http.calls[0].args[0], "/bots/a%2Fb/settings/plugins");
});

test("savePluginsSettings PUTs the selection and only a known version", async () => {
  const http = recording();
  const mod = load(http);

  await mod.savePluginsSettings("quill", { enabled: ["browser"] }, 5);
  const [path, method, body] = http.calls[0].args;
  assert.equal(path, "/bots/quill/settings/plugins");
  assert.equal(method, "PUT");
  assert.deepEqual(body, { value: { enabled: ["browser"] }, expected_version: 5 });

  await mod.savePluginsSettings("quill", { enabled: [] });
  assert.deepEqual(http.calls[1].args[2], { value: { enabled: [] } });
  assert.equal("expected_version" in http.calls[1].args[2], false);

  // An unreported list is omitted, never written as [].
  await mod.savePluginsSettings("quill", { enabled: null });
  assert.deepEqual(http.calls[2].args[2], { value: {} });
});

// ── The tri-state ───────────────────────────────────────────────────────

test("an unreported plugin list answers 'not reported' for every name", () => {
  const mod = load();
  assert.equal(mod.reportedState(null, "browser"), "not reported");
  assert.equal(mod.reportedState(null, "memory"), "not reported");
});

test("a reported list answers enabled/disabled per name", () => {
  const mod = load();
  assert.equal(mod.reportedState(["browser"], "browser"), "enabled");
  assert.equal(mod.reportedState(["browser"], "memory"), "disabled");
  assert.equal(mod.reportedState([], "browser"), "disabled");
});

// ── The panel ────────────────────────────────────────────────────────────

test("the panel takes the plugin catalogue from the caller", () => {
  assert.match(panel, /availablePlugins: string\[\]/);
});

test("an unreported plugin state is shown as 'not reported', never assumed enabled", () => {
  assert.match(panel, /baseline === null/);
  assert.match(panel, /did not report this bot&apos;s plugins/);
  assert.match(panel, /not reported/);
  assert.match(panel, /none is assumed enabled/);
  // Each row's badge comes from the tri-state helper, and the switch never
  // treats unknown as checked.
  assert.match(panel, /reportedState\(baseline, plugin\)/);
  assert.match(panel, /selected\?\.includes\(plugin\) \?\? false/);
});

test("the panel reads and writes through the settings client", () => {
  assert.match(panel, /from "@\/lib\/bot-tools-settings"/);
  assert.match(panel, /\bfetchPluginsSettings\b/);
  assert.match(panel, /\bsavePluginsSettings\b/);
});

test("save is gated on a real diff", () => {
  assert.match(panel, /selectionDiff\(baseline, selected\)\.changed/);
  assert.match(panel, /if \(saving \|\| !dirty\) return;/);
  assert.match(panel, /disabled=\{!dirty \|\| saving\}/);
});
