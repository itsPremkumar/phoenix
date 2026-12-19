import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Per-bot tools/skills settings: `GET`/`PUT /api/bots/{name}/settings/tools`
 * and the panel that renders them.
 *
 * The load-bearing pins:
 *   - an absent list is `null`, never `[]` (the "no default is invented" rule);
 *   - a sent-empty list stays `[]`, and a stored name the catalogue dropped is
 *     still shown;
 *   - a save happens only when the draft really differs, and it never writes
 *     an unreported list as an empty one;
 *   - the skills hub installs only through the repo's real route, and its
 *     no-installer state is a disabled action that names the missing
 *     capability.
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

const panel = readFileSync(
  new URL("../../src/components/bots/settings/ToolsSkillsPanel.tsx", import.meta.url),
  "utf8",
);
const client = readFileSync(new URL("../../src/lib/bot-tools-settings.ts", import.meta.url), "utf8");

// ── The parser ────────────────────────────────────────────────────────────

test("the parser maps the documented tools envelope", () => {
  const parsed = load().normalizeToolsSettings({
    section: "tools",
    value: { enabled_toolsets: ["files", "web"], enabled_tools: ["copywriting"] },
    version: 4,
    updated_at: "2026-12-01T00:00:00Z",
  });
  assert.equal(parsed.section, "tools");
  assert.deepEqual(parsed.value.enabled_toolsets, ["files", "web"]);
  assert.deepEqual(parsed.value.enabled_tools, ["copywriting"]);
  assert.equal(parsed.version, 4);
  assert.equal(parsed.updated_at, "2026-12-01T00:00:00Z");
});

test("an absent list is null, never []", () => {
  const mod = load();
  const absent = mod.normalizeToolsSettings({ value: {} });
  assert.equal(absent.value.enabled_toolsets, null);
  assert.equal(absent.value.enabled_tools, null);
  assert.equal(absent.version, null);
  assert.equal(absent.section, null);
  // A non-record answer is still "nothing reported", not a crash and not [].
  assert.deepEqual(mod.normalizeToolsSettings(null).value, {
    enabled_toolsets: null,
    enabled_tools: null,
  });
});

test("a sent-empty list stays distinct from an absent one", () => {
  const mod = load();
  const empty = mod.normalizeToolsSettings({ value: { enabled_toolsets: [], enabled_tools: [] } });
  assert.deepEqual(empty.value.enabled_toolsets, []);
  assert.deepEqual(empty.value.enabled_tools, []);
});

test("the parser tolerates a JSON-string value, alternate keys and a data wrapper", () => {
  const mod = load();
  assert.deepEqual(
    mod.normalizeToolsSettings({ value: '{"enabled_toolsets":["web"]}' }).value.enabled_toolsets,
    ["web"],
  );
  assert.deepEqual(mod.normalizeToolsSettings({ value: { toolsets: ["web"], tools: ["copy"] } }).value, {
    enabled_toolsets: ["web"],
    enabled_tools: ["copy"],
  });
  const wrapped = mod.normalizeToolsSettings({
    data: { section: "tools", value: { enabled_toolsets: ["web"] }, version: "7" },
  });
  assert.equal(wrapped.section, "tools");
  assert.deepEqual(wrapped.value.enabled_toolsets, ["web"]);
  assert.equal(wrapped.version, 7, "a numeric string version is coerced, not dropped");
});

test("non-array and non-string entries never become list items", () => {
  const mod = load();
  const parsed = mod.normalizeToolsSettings({
    value: { enabled_toolsets: "web", enabled_tools: [3, null, "copy", true] },
  });
  assert.equal(parsed.value.enabled_toolsets, null, "a scalar is not a one-item list");
  assert.deepEqual(parsed.value.enabled_tools, ["copy"]);
});

test("no default is invented for an unreported selection", () => {
  for (const key of ["enabled_toolsets", "enabled_tools"]) {
    assert.doesNotMatch(
      client,
      new RegExp(`${key}\\s*(?:\\?\\?|\\|\\|)\\s*\\[\\s*\\]`),
      `${key} must not be defaulted to []`,
    );
  }
  const parsed = load().normalizeToolsSettings({ value: {} });
  assert.equal(parsed.value.enabled_toolsets, null);
  assert.equal(parsed.value.enabled_tools, null);
});

// ── The routes ────────────────────────────────────────────────────────────

test("fetchToolsSettings reads the per-bot route with an encoded name", async () => {
  const http = recording();
  await load(http).fetchToolsSettings("a/b");
  assert.equal(http.calls.length, 1);
  assert.equal(http.calls[0].kind, "get");
  assert.equal(http.calls[0].args[0], "/bots/a%2Fb/settings/tools");
});

test("saveToolsSettings PUTs only reported lists and a known version", async () => {
  const http = recording();
  const mod = load(http);

  await mod.saveToolsSettings("quill", { enabled_toolsets: ["web"], enabled_tools: [] }, 4);
  const [path, method, body] = http.calls[0].args;
  assert.equal(path, "/bots/quill/settings/tools");
  assert.equal(method, "PUT");
  assert.deepEqual(body, {
    value: { enabled_toolsets: ["web"], enabled_tools: [] },
    expected_version: 4,
  });

  // An unreported list is omitted, not written as [].
  await mod.saveToolsSettings("quill", { enabled_toolsets: null, enabled_tools: null });
  assert.deepEqual(http.calls[1].args[2], { value: {} });
  assert.equal("expected_version" in http.calls[1].args[2], false);
});

// ── Toggle diffs ─────────────────────────────────────────────────────────

test("an untouched draft is not a change, even over an unreported baseline", () => {
  const mod = load();
  assert.equal(mod.selectionDiff(["a"], ["a"]).changed, false);
  assert.equal(mod.selectionDiff(null, []).changed, false);
  assert.equal(mod.selectionDiff(null, null).changed, false);
  assert.equal(mod.selectionDiff([], []).changed, false);
});

test("sameSelection compares contents, not order, and never equates null with []", () => {
  const mod = load();
  assert.equal(mod.sameSelection(["a", "b"], ["b", "a"]), true);
  assert.equal(mod.sameSelection(null, []), false);
  assert.equal(mod.sameSelection(null, null), true);
  assert.equal(mod.sameSelection(["a"], ["a", "b"]), false);
});

test("a toggle diff names exactly what changed", () => {
  const mod = load();
  assert.deepEqual(mod.selectionDiff(["a"], ["a", "b"]), { changed: true, added: ["b"], removed: [] });
  assert.deepEqual(mod.selectionDiff(["a", "b"], ["b"]), { changed: true, added: [], removed: ["a"] });
  assert.equal(mod.selectionDiff(null, ["a"]).changed, true);
  assert.equal(mod.selectionDiff([], ["a"]).changed, true);
});

test("toggling applies to the draft, not the reported list", () => {
  const mod = load();
  assert.deepEqual(mod.toggleSelection(null, "a", true), ["a"]);
  assert.deepEqual(mod.toggleSelection(["a", "b"], "a", false), ["b"]);
  assert.deepEqual(mod.toggleSelection(["a"], "a", true), ["a"]);
});

test("reportedState never assumes enabled", () => {
  const mod = load();
  assert.equal(mod.reportedState(null, "x"), "not reported");
  assert.equal(mod.reportedState([], "x"), "disabled");
  assert.equal(mod.reportedState(["x"], "x"), "enabled");
  assert.equal(mod.reportedState(["x"], "y"), "disabled");
});

test("the merged catalogue keeps stored names it no longer lists", () => {
  const mod = load();
  assert.deepEqual(mod.mergeNames(["a"], ["b", "a"]), ["a", "b"]);
  assert.deepEqual(mod.mergeNames([], null), []);
});

test("installAvailability names the missing capability", () => {
  const mod = load();
  const missing = mod.installAvailability(null);
  assert.equal(missing.available, false);
  assert.match(missing.reason, /install route/i);
  assert.deepEqual(mod.installAvailability(async () => "ok"), { available: true, reason: null });
});

// ── The panel ────────────────────────────────────────────────────────────

test("the panel takes its catalogues from the caller", () => {
  assert.match(panel, /availableToolsets: string\[\]/);
  assert.match(panel, /availableSkills: string\[\]/);
});

test("the panel reads and writes through the settings client", () => {
  assert.match(panel, /from "@\/lib\/bot-tools-settings"/);
  assert.match(panel, /\bfetchToolsSettings\b/);
  assert.match(panel, /\bsaveToolsSettings\b/);
});

test("an unreported list renders as 'not reported', never as disabled or enabled", () => {
  assert.match(panel, /reported === null \? "not reported"/);
  assert.match(panel, /did not report the enabled/);
  assert.match(panel, /Nothing is shown as enabled/);
  assert.match(panel, /reportedState\(reported, item\)/);
});

test("the search filter narrows both lists", () => {
  assert.match(panel, /placeholder="Search toolsets and skills…"/);
  assert.match(panel, /names\.filter\(matches\)/);
});

test("save is gated on a real diff", () => {
  assert.match(panel, /selectionDiff\(baseline\.enabled_toolsets, selectedToolsets\)\.changed/);
  assert.match(panel, /selectionDiff\(baseline\.enabled_tools, selectedSkills\)\.changed/);
  assert.match(panel, /if \(saving \|\| !dirty\) return;/);
  assert.match(panel, /disabled=\{!dirty \|\| saving\}/);
});

test("the skills hub installs through the repo's real route and never fakes success", () => {
  assert.match(panel, /Skills hub/);
  assert.match(panel, /import \{ installSkill as defaultInstallSkill \} from "@\/lib\/skills"/);
  assert.match(panel, /installAvailability/);
  // The message shown is the server's answer, not a local success string.
  assert.match(panel, /setNotice\(await installer\(skill\)\)/);
  assert.doesNotMatch(panel, /setNotice\(`Installed/);
});

test("the skills hub's no-installer state is disabled and explains why", () => {
  assert.match(panel, /!install\.available/);
  assert.match(panel, /Installing skills is unavailable/);
  assert.match(panel, /disabled=\{!install\.available \|\| installing !== null\}/);
  assert.match(panel, /title=\{install\.available \? undefined : install\.reason \?\? undefined\}/);
});
