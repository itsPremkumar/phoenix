// bot-access-settings-view.test.mjs — per-bot Providers & Keys and Safety &
// Approvals.
//
// The client half (`lib/bot-access-settings.ts`) is loaded from its real
// TypeScript source with only `./http` stubbed, so every parser and payload
// assertion exercises production code. The view assertions are source pins on
// the two panels: no credential input exists in the providers panel at all,
// and an unreported approval mode is never preselected.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const compile = (name) =>
  ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

const http = {
  calls: [],
  responses: [],
  async get(path) {
    http.calls.push({ method: "GET", path });
    return http.responses.shift();
  },
  async send(path, method, payload) {
    http.calls.push({ method, path, payload });
    return http.responses.shift();
  },
};

function load() {
  const exports = {};
  new Function("exports", "require", "module", compile("bot-access-settings"))(
    exports,
    (dependency) => {
      if (dependency === "./http") return http;
      if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
      if (dependency === "./coerce") return stubModuleExports("./coerce");
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
    { exports },
  );
  return exports;
}

const mod = load();

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const providersPanel = read("../../src/components/bots/settings/ProvidersKeysPanel.tsx");
const safetyPanel = read("../../src/components/bots/settings/SafetyApprovalsPanel.tsx");
const sectionEditor = read("../../src/components/bots/settings/section-editor.ts");
const client = read("../../src/lib/bot-access-settings.ts");

/* ── Provider parser tolerance ──────────────────────────────────────────── */

test("provider parser accepts the value envelope and a bare value", () => {
  const enveloped = mod.normalizeProviderSettings({
    bot: "quill",
    value: {
      routing: [{ provider: "openai" }],
      fallbacks: ["openai"],
      pools: [{ id: "pool-a" }],
    },
  });
  assert.deepEqual(
    enveloped.routing.map((entry) => entry.id),
    ["openai"],
  );
  assert.deepEqual(enveloped.fallbacks, ["openai"]);
  assert.deepEqual(
    enveloped.pools.map((entry) => entry.id),
    ["pool-a"],
  );

  const bare = mod.normalizeProviderSettings({ routing: [] });
  assert.deepEqual(bare.routing, []);
  assert.equal(bare.fallbacks, null);
  assert.equal(bare.pools, null);
});

test("provider parser keeps absence null and a sent-empty list []", () => {
  const absent = mod.normalizeProviderSettings({ value: {} });
  assert.equal(absent.routing, null);
  assert.equal(absent.fallbacks, null);
  assert.equal(absent.pools, null);

  const empty = mod.normalizeProviderSettings({ value: { routing: [], fallbacks: [], pools: [] } });
  assert.deepEqual(empty.routing, []);
  assert.deepEqual(empty.fallbacks, []);
  assert.deepEqual(empty.pools, []);
});

test("provider parser tolerates string entries and alternate id keys", () => {
  const parsed = mod.normalizeProviderSettings({
    value: {
      routing: ["anthropic", { provider_id: "openai" }, { name: "local" }, null, 42],
      // A mixed fallback list keeps its strings; non-strings are not invented.
      fallbacks: ["openai", 42, null, "backup"],
      pools: "not-a-list",
    },
  });
  assert.deepEqual(
    parsed.routing.map((entry) => entry.id),
    ["anthropic", "openai", "local"],
  );
  assert.deepEqual(parsed.fallbacks, ["openai", "backup"]);
  assert.equal(parsed.pools, null);
});

test("providerAccounts reports only a status the server sent", () => {
  const settings = mod.normalizeProviderSettings({
    value: {
      pools: [{ provider: "a", status: "ready" }, { provider: "b" }],
      routing: [
        { provider: "a", status: "ignored" },
        { provider: "c", health: "ok" },
      ],
    },
  });
  assert.deepEqual(mod.providerAccounts(settings), [
    { id: "a", status: "ready" },
    { id: "b", status: null },
    { id: "c", status: "ok" },
  ]);
});

/* ── Secret hygiene ─────────────────────────────────────────────────────── */

test("provider parsing strips credential-shaped fields and raw-key values", () => {
  const parsed = mod.normalizeProviderSettings({
    value: {
      routing: [
        {
          provider: "openai",
          api_key: "sk-live-1234567890",
          headers: { Authorization: "Bearer x", "x-org": "acme" },
          note: "sk-live-abcdefgh",
        },
      ],
      pools: [
        {
          provider: "openai",
          key_env: "OPENAI_API_KEY",
          credentials: { token: "tok-123", region: "us" },
        },
      ],
    },
  });
  const serialized = JSON.stringify(parsed);
  assert.doesNotMatch(serialized, /sk-live/);
  assert.doesNotMatch(serialized, /tok-123/);
  assert.doesNotMatch(serialized, /Authorization/);
  // key_env names where a key lives; it is not a key.
  assert.equal(parsed.pools[0].raw.key_env, "OPENAI_API_KEY");
  // A container named `credentials` is dropped whole rather than filtered.
  assert.equal(parsed.pools[0].raw.credentials, undefined);
  assert.deepEqual(parsed.routing[0].raw.headers, { "x-org": "acme" });
});

test("the save payload never contains a secret field", () => {
  const settings = mod.normalizeProviderSettings({
    value: { routing: [{ provider: "openai", api_key: "sk-live-1234567890" }] },
  });
  const payload = mod.providerSettingsPayload(mod.providerSettingsDraft(settings));
  assert.doesNotMatch(JSON.stringify(payload), /sk-live/);
  assert.equal(payload.routing[0].provider, "openai");
});

/* ── Reorder semantics ──────────────────────────────────────────────────── */

test("moveEntry swaps neighbours, refuses out-of-range moves and never mutates", () => {
  const source = ["a", "b", "c"];
  assert.deepEqual(mod.moveEntry(source, 2, -1), ["a", "c", "b"]);
  assert.deepEqual(mod.moveEntry(source, 0, -1), ["a", "b", "c"]);
  assert.deepEqual(mod.moveEntry(source, 2, 1), ["a", "b", "c"]);
  assert.deepEqual(source, ["a", "b", "c"]);
  assert.notEqual(mod.moveEntry(source, 2, -1), source);
});

test("routing order round-trips through the payload", () => {
  const settings = mod.normalizeProviderSettings({
    value: { routing: [{ provider: "a" }, { provider: "b" }, { provider: "c" }] },
  });
  const draft = mod.providerSettingsDraft(settings);
  draft.routing = mod.moveEntry(draft.routing, 2, -1);
  const payload = mod.providerSettingsPayload(draft);
  assert.deepEqual(
    payload.routing.map((entry) => entry.provider),
    ["a", "c", "b"],
  );
});

test("addProviderId appends once and refuses empty/duplicates", () => {
  const base = [{ id: "a", raw: { provider: "a" } }];
  assert.deepEqual(
    mod.addProviderId(base, " b ").map((entry) => entry.id),
    ["a", "b"],
  );
  assert.deepEqual(mod.addProviderId(base, "a"), base);
  assert.deepEqual(mod.addProviderId(base, "  "), base);
  assert.deepEqual(mod.removeAt(["a", "b", "c"], 1), ["a", "c"]);
  assert.deepEqual(mod.addUniqueString(["a"], "a"), ["a"]);
  assert.deepEqual(mod.addUniqueString(["a"], "b"), ["a", "b"]);
});

test("an unreported provider list is omitted from the payload, never sent as []", () => {
  const settings = mod.normalizeProviderSettings({ value: { routing: [{ provider: "a" }] } });
  const payload = mod.providerSettingsPayload(mod.providerSettingsDraft(settings));
  assert.deepEqual(payload, { routing: [{ provider: "a" }] });
  assert.equal("fallbacks" in payload, false);
  assert.equal("pools" in payload, false);
});

/* ── Approval mode round-trip ───────────────────────────────────────────── */

test("approval mode and guardrails round-trip with their JSON types", () => {
  const settings = mod.normalizeSafetySettings({
    value: {
      approval_mode: "smart",
      guardrails: { auto_approve_reads: true, max_spend: 5, label: "5", nested: { a: 1 } },
    },
  });
  assert.equal(settings.approval_mode, "smart");
  const payload = mod.safetyPayload(mod.safetySettingsDraft(settings));
  assert.equal(payload.approval_mode, "smart");
  assert.deepEqual(payload.guardrails, {
    auto_approve_reads: true,
    max_spend: 5,
    // Untouched string "5" stays a string; it is only a number when edited.
    label: "5",
    nested: { a: 1 },
  });
});

test("an unreported safety setting stays absent and is never defaulted into the payload", () => {
  const settings = mod.normalizeSafetySettings({ value: {} });
  assert.equal(settings.approval_mode, null);
  assert.equal(settings.guardrails, null);
  assert.equal(mod.approvalModeLabel(null), "not reported");
  const payload = mod.safetyPayload(mod.safetySettingsDraft(settings));
  assert.deepEqual(payload, {});
  assert.equal("approval_mode" in payload, false);
  assert.equal("guardrails" in payload, false);
});

test("an unknown approval mode is preserved verbatim", () => {
  const settings = mod.normalizeSafetySettings({ value: { approval_mode: "paranoid" } });
  assert.equal(settings.approval_mode, "paranoid");
  assert.equal(mod.isApprovalMode("paranoid"), false);
  assert.match(mod.approvalModeLabel("paranoid"), /unknown to this build/);
  assert.equal(mod.safetyPayload(mod.safetySettingsDraft(settings)).approval_mode, "paranoid");
});

test("an edited guardrail value is parsed, an untouched one keeps its original type", () => {
  const settings = mod.normalizeSafetySettings({
    value: { guardrails: { retries: "3", dry_run: "false" } },
  });
  const draft = mod.safetySettingsDraft(settings);
  assert.deepEqual(mod.guardrailsToObject(draft.guardrails), { retries: "3", dry_run: "false" });
  draft.guardrails[0].text = "5";
  draft.guardrails[1].text = "true";
  assert.deepEqual(mod.guardrailsToObject(draft.guardrails), { retries: 5, dry_run: true });
});

test("an empty guardrail object is reported-empty, not absent", () => {
  const settings = mod.normalizeSafetySettings({ value: { guardrails: {} } });
  assert.deepEqual(settings.guardrails, []);
  assert.deepEqual(mod.safetyPayload(mod.safetySettingsDraft(settings)).guardrails, {});
});

/* ── Transport ─────────────────────────────────────────────────────────── */

test("providers fetch/save use the per-bot settings route and the value envelope", async () => {
  http.calls.length = 0;
  http.responses.length = 0;

  http.responses.push({ value: { routing: [{ provider: "a" }] } });
  const fetched = await mod.fetchBotProviderSettings("a/b");
  assert.equal(http.calls[0].method, "GET");
  assert.equal(http.calls[0].path, "/bots/a%2Fb/settings/providers");
  assert.deepEqual(
    fetched.routing.map((entry) => entry.id),
    ["a"],
  );

  http.responses.push({ value: { routing: [{ provider: "a" }], fallbacks: ["b"] } });
  await mod.saveBotProviderSettings("quill", { routing: [{ provider: "a" }], fallbacks: ["b"] });
  assert.equal(http.calls[1].method, "PUT");
  assert.equal(http.calls[1].path, "/bots/quill/settings/providers");
  assert.deepEqual(http.calls[1].payload, {
    value: { routing: [{ provider: "a" }], fallbacks: ["b"] },
  });
});

test("safety fetch/save use the per-bot settings route and the value envelope", async () => {
  http.calls.length = 0;
  http.responses.length = 0;

  http.responses.push({ value: { approval_mode: "manual" } });
  const fetched = await mod.fetchBotSafetySettings("quill");
  assert.equal(http.calls[0].method, "GET");
  assert.equal(http.calls[0].path, "/bots/quill/settings/safety");
  assert.equal(fetched.approval_mode, "manual");

  http.responses.push({ value: { approval_mode: "off", guardrails: { dry_run: true } } });
  await mod.saveBotSafetySettings("quill", { approval_mode: "off", guardrails: { dry_run: true } });
  assert.equal(http.calls[1].method, "PUT");
  assert.equal(http.calls[1].path, "/bots/quill/settings/safety");
  assert.deepEqual(http.calls[1].payload, {
    value: { approval_mode: "off", guardrails: { dry_run: true } },
  });
});

/* ── View pins ─────────────────────────────────────────────────────────── */

test("the providers panel offers no secret input", () => {
  assert.doesNotMatch(providersPanel, /type=["']password["']/);
  assert.doesNotMatch(providersPanel, /sk-[A-Za-z0-9]/);
  assert.doesNotMatch(providersPanel, /api[_-]?key/i);
  assert.match(providersPanel, /key not shown/);
  assert.match(providersPanel, /status not reported/);
  assert.match(providersPanel, /workspaceViewUrl\("settings"\)/);
  assert.match(providersPanel, /Keys are managed by the operator/);
});

test("the safety panel explains every mode and never preselects an unreported one", () => {
  for (const mode of ["smart", "manual", "off"]) {
    assert.match(safetyPanel, new RegExp(`\\b${mode}\\b`));
  }
  assert.match(safetyPanel, /APPROVAL_MODE_EXPLANATIONS\[mode\]/);
  assert.match(safetyPanel, /none of the options below is preselected/);
  assert.doesNotMatch(safetyPanel, /\?\?\s*["'](?:smart|manual|off)["']/);
  assert.match(sectionEditor, /setSaveError\(errMsg\(err\)\)/);
});

test("both panels go through the per-bot settings client", () => {
  assert.match(providersPanel, /fetchBotProviderSettings/);
  assert.match(providersPanel, /saveBotProviderSettings/);
  assert.match(safetyPanel, /fetchBotSafetySettings/);
  assert.match(safetyPanel, /saveBotSafetySettings/);
  assert.doesNotMatch(client, /type=["']password["']/);
});
