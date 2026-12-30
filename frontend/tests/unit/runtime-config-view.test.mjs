// runtime-config-view.test.mjs — the runtime-configuration admin surface.
//
// The client half (`lib/runtime-config.ts`) is loaded from its real TypeScript
// source through the shared module loader, with only `./http` stubbed, so every
// parser, sanitiser and transport assertion exercises production code. The view
// assertions are source pins on `RuntimeConfigSection.tsx`: the provider-key
// input is a write-only password field that clears BEFORE the request, and no
// state ever receives the secret.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createHttpHandlerHarness } from "../support/http-answer-harness.mjs";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const mod = await import(
  moduleUrl("runtime-config", {
    stubs: { "./http": httpUrl, "./api-envelope": moduleUrl("api-envelope") },
  })
);
const http = await import(httpUrl);

const { calls, respond } = createHttpHandlerHarness(http.setHttpHandler);

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const section = read("../../src/components/sections/RuntimeConfigSection.tsx");

/* ── Section parser tolerance ────────────────────────────────────────────── */

test("section parser accepts the sections envelope and a bare section map", () => {
  const enveloped = mod.normalizeRuntimeConfig({
    sections: {
      model_catalog: {
        value: { models: ["a"] },
        version: "7",
        source: "models.toml",
        updated_at: "2026-12-06T00:00:00Z",
      },
      operator_selections: { value: { default_model: "a" } },
    },
  });
  const model = mod.runtimeSection(enveloped, "model_catalog");
  assert.equal(model.version, 7, "a numeric-string version is tolerated");
  assert.equal(model.source, "models.toml");
  assert.equal(model.updatedAt, "2026-12-06T00:00:00Z");
  assert.deepEqual(model.value, { models: ["a"] });
  assert.deepEqual(mod.runtimeSection(enveloped, "operator_selections").value, {
    default_model: "a",
  });

  const bare = mod.normalizeRuntimeConfig({ limits: { value: { max_body: 1024 } } });
  assert.deepEqual(mod.runtimeSection(bare, "limits").value, { max_body: 1024 });
});

test("absence is preserved: an unreported section stays unreported", () => {
  const config = mod.normalizeRuntimeConfig({
    sections: { model_catalog: { version: 2 } },
  });
  const model = mod.runtimeSection(config, "model_catalog");
  assert.equal(model.reported, true);
  assert.equal(model.hasValue, false, "a version without a value is not an empty value");
  assert.equal(model.source, null);
  assert.equal(model.updatedAt, null);

  assert.equal(mod.runtimeSection(config, "custom_thing"), null);
  const rows = mod.runtimeSectionRows(config);
  assert.deepEqual(
    rows.map((row) => row.id),
    ["model_catalog", "operator_selections", "plugin_enablement", "workspace_settings"],
    "the canonical section list is exactly the Gateway's Section::ALL",
  );
  assert.equal(rows.find((row) => row.id === "workspace_settings").entry, null);
  assert.equal(rows.find((row) => row.id === "workspace_settings").label, "Workspace");
});

test("the canonical catalogue matches the sections the Gateway accepts", () => {
  assert.deepEqual(
    mod.RUNTIME_CONFIG_SECTIONS.map((definition) => definition.id),
    ["model_catalog", "operator_selections", "plugin_enablement", "workspace_settings"],
  );
  // `security`/`limits` are boot-config subsections, not runtime-config
  // sections: the server's Section::ALL has no such rows and PUT rejects them.
  assert.equal(
    mod.RUNTIME_CONFIG_SECTIONS.some((definition) => definition.id === "security"),
    false,
  );
  assert.equal(
    mod.RUNTIME_CONFIG_SECTIONS.some((definition) => definition.id === "limits"),
    false,
  );
});

test("unknown sections the Gateway reports are kept after the canonical list", () => {
  const config = mod.normalizeRuntimeConfig({
    sections: { custom_thing: { value: { enabled: true } } },
  });
  const rows = mod.runtimeSectionRows(config);
  assert.equal(rows.length, 5);
  assert.equal(rows[4].id, "custom_thing");
  assert.equal(rows[4].label, "custom_thing");
  assert.deepEqual(rows[4].entry.value, { enabled: true });
});

test("the Rust host's sections array is normalised to the section map", () => {
  // GET /admin/config answers `sections` as an ARRAY of section rows plus a
  // `count`, not a map keyed by id. Reading it as a map made every canonical
  // section render "not reported" while the server had sent them all.
  const config = mod.normalizeRuntimeConfig({
    sections: [
      {
        section: "model_catalog",
        version: 3,
        source: "admin",
        updated_at: "2026-12-17T00:00:00Z",
        value: { models: ["a"] },
      },
      {
        section: "workspace_settings",
        version: 1,
        source: "admin",
        updated_at: null,
        value: { ui: { theme_id: "dark" } },
      },
    ],
    count: 2,
  });
  const model = mod.runtimeSection(config, "model_catalog");
  assert.equal(model.version, 3);
  assert.equal(model.source, "admin");
  assert.equal(model.updatedAt, "2026-12-17T00:00:00Z");
  assert.deepEqual(model.value, { models: ["a"] });
  assert.deepEqual(mod.runtimeSection(config, "workspace_settings").value, {
    ui: { theme_id: "dark" },
  });
  // The array items are sections - not a section called "sections" plus a
  // metadata row called "count".
  assert.deepEqual(
    config.sections.map((entry) => entry.section),
    ["model_catalog", "workspace_settings"],
  );
  const rows = mod.runtimeSectionRows(config);
  assert.equal(rows.find((row) => row.id === "model_catalog").entry.version, 3);
  assert.equal(rows.find((row) => row.id === "operator_selections").entry, null);
});

/* ── Secret hygiene: read and write ─────────────────────────────────────── */

test("section parsing strips credential-shaped fields and raw-key values", () => {
  const config = mod.normalizeRuntimeConfig({
    sections: {
      workspace_settings: {
        value: {
          api_key: "sk-live-1234567890",
          headers: { Authorization: "Bearer x", "x-org": "acme" },
          note: "sk-live-abcdefgh",
          key_env: "OPENAI_API_KEY",
          key_name: "primary",
          nested: { password: "hunter2", token: "tok-123", keep: true },
        },
      },
    },
  });
  const value = mod.runtimeSection(config, "workspace_settings").value;
  const serialized = JSON.stringify(config);
  assert.doesNotMatch(serialized, /sk-live/);
  assert.doesNotMatch(serialized, /hunter2/);
  assert.doesNotMatch(serialized, /tok-123/);
  assert.doesNotMatch(serialized, /Authorization/);
  // key_env/key_name say where a key lives; they are not the key.
  assert.equal(value.key_env, "OPENAI_API_KEY");
  assert.equal(value.key_name, "primary");
  assert.deepEqual(value.headers, { "x-org": "acme" });
  assert.deepEqual(value.nested, { keep: true });
});

test("secret detection matches the server rule: measurements are not secrets", () => {
  // `token` as a substring is not a credential: these are the keys the old
  // rule destroyed (max_tokens was stored as `[REDACTED]`).
  for (const name of [
    "max_tokens",
    "max_output_tokens",
    "token_budget",
    "tokenizer",
    "token_count",
    "tokens_in",
    "tokens_out",
    "token_limit",
    "token_expires_at",
    "key_env",
    "key_id",
    "key_name",
    "api_key_env",
    "auth_enabled",
  ]) {
    assert.equal(mod.isSecretFieldName(name), false, name);
  }
  for (const name of [
    "token",
    "access_token",
    "refresh_token",
    "api_token",
    "botToken",
    "api_key",
    "apikey",
    "client_secret",
    "password",
    "authorization",
    "bearer",
    "private_key",
    "auth_token",
    "key",
  ]) {
    assert.equal(mod.isSecretFieldName(name), true, name);
  }
});

test("benign token settings survive sanitising; redacted placeholders are kept", () => {
  const value = mod.sanitizeConfigValue({
    max_tokens: 4096,
    max_output_tokens: 8192,
    token_budget: 1000,
    tokenizer: "cl100k",
    access_token: "tok-real",
    api_key: "[REDACTED]",
    nested: { api_key: "sk-live-1234567890", token: "[REDACTED]" },
  });
  assert.deepEqual(value, {
    max_tokens: 4096,
    max_output_tokens: 8192,
    token_budget: 1000,
    tokenizer: "cl100k",
    // A placeholder is not a secret: it stays so the server can restore the
    // stored value instead of the save erasing it.
    api_key: "[REDACTED]",
    nested: { token: "[REDACTED]" },
  });
});

test("every section write is sanitised and carries expected_version only when known", async () => {
  respond(() => ({ value: { keep: 1 }, version: 3, source: "admin", updated_at: null }));
  await mod.saveRuntimeConfigSection(
    "workspace_settings",
    { api_key: "sk-live-1234567890", nested: { token: "tok-123", region: "us" }, keep: 1 },
    2,
  );
  assert.equal(calls[0].method, "PUT");
  assert.equal(calls[0].path, "/admin/config/workspace_settings");
  assert.deepEqual(calls[0].payload, {
    value: { keep: 1, nested: { region: "us" } },
    expected_version: 2,
  });
  assert.doesNotMatch(JSON.stringify(calls[0].payload), /sk-live|tok-123/);

  respond(() => ({ value: { max: 1 }, version: 4 }));
  await mod.saveRuntimeConfigSection("model_catalog", { max: 1 }, null);
  assert.equal(
    "expected_version" in calls[0].payload,
    false,
    "an unknown version is omitted, never sent as 0",
  );
});

test("a save keeps token measurements unchanged", async () => {
  respond(() => ({ value: { max_tokens: 4096 }, version: 1, applied: false, note: "stored" }));
  await mod.saveRuntimeConfigSection(
    "model_catalog",
    { max_tokens: 4096, max_output_tokens: 8192, token_budget: 10, tokenizer: "cl100k" },
    1,
  );
  assert.deepEqual(calls[0].payload, {
    value: { max_tokens: 4096, max_output_tokens: 8192, token_budget: 10, tokenizer: "cl100k" },
    expected_version: 1,
  });
});

test("a write's applied/note verdict is kept, not discarded", async () => {
  respond(() => ({
    section: "model_catalog",
    value: { max_tokens: 1 },
    version: 2,
    applied: false,
    note: "stored; the live runtime-config snapshot is applied by the reload coordinator",
  }));
  const entry = await mod.saveRuntimeConfigSection("model_catalog", { max_tokens: 1 }, 1);
  assert.equal(entry.applied, false);
  assert.match(entry.note, /reload coordinator/);

  respond(() => ({ value: {}, version: 3 }));
  const plain = await mod.saveRuntimeConfigSection("model_catalog", {}, 2);
  assert.equal(plain.applied, null, "an unreported verdict stays null, never invented as applied");
  assert.equal(plain.note, null);
});

test("provider key rows expose ref/status/added_at and never a key value", () => {
  const rows = mod.normalizeProviderKeys({
    keys: [
      { ref: "key-1", status: "active", added_at: "2026-01-01", key: "sk-live-1234567890" },
      { ref: "key-2", status: { state: "cooling", reason: "429" }, added_at: null },
      { ref: "", status: "active" },
      { status: "active" },
    ],
  });
  assert.deepEqual(rows, [
    { ref: "key-1", status: "active", addedAt: "2026-01-01" },
    { ref: "key-2", status: "cooling", addedAt: null },
  ]);
  assert.doesNotMatch(JSON.stringify(rows), /sk-live/);
});

test("adding a key never echoes the secret, even when the server does", async () => {
  respond((_path, _method, payload) => ({ ref: "key-9", status: "active", key: payload.key }));
  const receipt = await mod.addProviderKey("openai", "sk-live-1234567890");
  assert.deepEqual(receipt, { ref: "key-9", status: "active" });
  assert.doesNotMatch(JSON.stringify(receipt), /sk-live/);
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/admin/providers/openai/keys");
  assert.deepEqual(
    calls[0].payload,
    { key: "sk-live-1234567890" },
    "the key is write-only input, sent once",
  );
});

test("provider ids and key refs are URL-encoded on every route", async () => {
  respond((_path, method) => (method === "GET" ? { keys: [] } : { removed: true }));
  await mod.listProviderKeys("a/b");
  assert.equal(calls[0].path, "/admin/providers/a%2Fb/keys");
  await mod.deleteProviderKey("a/b", "key/1");
  assert.equal(calls[1].method, "DELETE");
  assert.equal(calls[1].path, "/admin/providers/a%2Fb/keys/key%2F1");
  assert.equal(await mod.deleteProviderKey("a/b", "key/1"), true);
});

/* ── Reload ─────────────────────────────────────────────────────────────── */

test("reload reports applied/version/reason verbatim and never invents a verdict", async () => {
  respond(() => ({ applied: true, version: 8, reason: "runtime configuration reloaded" }));
  assert.deepEqual(await mod.reloadRuntimeConfig(), {
    applied: true,
    version: 8,
    reason: "runtime configuration reloaded",
  });
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/admin/config/reload");

  respond(() => ({
    applied: false,
    reason: "no runtime-config reload hook is installed in this server composition",
  }));
  assert.deepEqual(await mod.reloadRuntimeConfig(), {
    applied: false,
    version: null,
    reason: "no runtime-config reload hook is installed in this server composition",
  });

  respond(() => ({}));
  assert.deepEqual(await mod.reloadRuntimeConfig(), { applied: null, version: null, reason: null });
});

/* ── Editor helpers ─────────────────────────────────────────────────────── */

test("the JSON editor reports invalid text and compares values order-independently", () => {
  const invalid = mod.parseConfigEditorText("{ not json");
  assert.equal(invalid.ok, false);
  assert.equal(typeof invalid.error, "string");
  assert.deepEqual(mod.parseConfigEditorText('{"a":1}'), { ok: true, value: { a: 1 } });

  assert.equal(mod.configValuesEqual({ a: 1, b: [2, { c: 3 }] }, { b: [2, { c: 3 }], a: 1 }), true);
  assert.equal(mod.configValuesEqual({ a: 1 }, { a: 2 }), false);
  assert.equal(mod.configValuesEqual([1, 2], [2, 1]), false);
});

test("a 409 is named as a stale conflict; a 400 keeps the Gateway's reason", () => {
  const conflict = Object.assign(new Error("stale"), { status: 409 });
  assert.equal(mod.isStaleConflict(conflict), true);
  assert.match(mod.configSaveFailure(conflict), /changed on the server/);
  assert.match(mod.configSaveFailure(conflict), /Reload from disk/);

  const invalid = Object.assign(new Error("unknown field: nope"), { status: 400 });
  assert.match(mod.configSaveFailure(invalid), /unknown field: nope/);
  assert.equal(mod.isStaleConflict(invalid), false);
});

test("provider key statuses are shown verbatim, or not reported", () => {
  assert.equal(mod.providerKeyStatusLabel(null), "not reported");
  assert.equal(mod.providerKeyStatusLabel("active"), "active");
  assert.equal(mod.providerKeyStatusTone("active"), "green");
  assert.equal(mod.providerKeyStatusTone("cooling"), "amber");
  assert.equal(mod.providerKeyStatusTone("invalid"), "red");
  assert.equal(mod.providerKeyStatusTone("mystery"), "gray");
});

/* ── UI defaults ───────────────────────────────────────────────────────── */

test("ui defaults: the workspace default is applied to a new session", () => {
  const defaults = mod.normalizeUiDefaults({
    ui: {
      theme_id: "dark",
      locale: "fr-CA",
      page_size: 25,
      pagination: { default_page_size: 25, max_page_size: 100 },
      refresh: { list_refresh_ms: 5000, poll_backoff_base_ms: 1000, poll_backoff_max_ms: 30000 },
    },
  });
  assert.deepEqual(defaults, {
    themeId: "dark",
    locale: "fr-CA",
    pageSize: 25,
    pagination: { defaultPageSize: 25, maxPageSize: 100 },
    refresh: { listRefreshMs: 5000, pollBackoffBaseMs: 1000, pollBackoffMaxMs: 30000 },
  });
  assert.deepEqual(mod.uiDefaultsProblems(defaults), []);

  const effective = mod.resolveUiDefaults(defaults);
  assert.equal(effective.themeId.value, "dark");
  assert.equal(effective.themeId.source, "default");
  assert.equal(effective.locale.value, "fr-CA");
  assert.equal(effective.pageSize.value, 25);
  assert.equal(effective.pageSize.source, "default");
});

test("ui defaults: an unknown theme or locale is rejected, never applied", () => {
  const defaults = mod.normalizeUiDefaults({ theme_id: "neon", locale: "not a locale" });
  const problems = mod.uiDefaultsProblems(defaults);
  assert.ok(problems.some((problem) => problem.field === "ui.theme_id"));
  assert.ok(problems.some((problem) => problem.field === "ui.locale"));

  const effective = mod.resolveUiDefaults(defaults);
  assert.equal(effective.themeId.value, "system", "the invalid theme falls back");
  assert.equal(effective.themeId.source, "fallback");
  assert.equal(effective.locale.value, "en");
  assert.equal(effective.locale.source, "fallback");
});

test("ui defaults: a valid per-user override wins; an invalid one is ignored", () => {
  const defaults = mod.normalizeUiDefaults({ theme_id: "dark", locale: "en", page_size: 25 });
  const effective = mod.resolveUiDefaults(defaults, {
    themeId: "light",
    locale: "de-DE",
    pageSize: 10,
  });
  assert.equal(effective.themeId.value, "light");
  assert.equal(effective.themeId.source, "override");
  assert.equal(effective.locale.value, "de-DE");
  assert.equal(effective.pageSize.value, 10);
  assert.equal(effective.pageSize.source, "override");

  const ignored = mod.resolveUiDefaults(defaults, { themeId: "neon" });
  assert.equal(ignored.themeId.value, "dark", "the workspace default still applies");
  assert.equal(ignored.themeId.source, "default");
  assert.ok(ignored.problems.some((problem) => problem.field === "override.theme_id"));
});

test("ui defaults: page size and refresh cadences are bounded", () => {
  const problems = (value) => mod.uiDefaultsProblems(mod.normalizeUiDefaults(value));
  assert.ok(problems({ page_size: 0 }).some((p) => p.field === "ui.page_size"));
  assert.ok(problems({ page_size: 501 }).some((p) => p.field === "ui.page_size"));
  assert.ok(problems({ page_size: 2.5 }).some((p) => p.field === "ui.page_size"));
  assert.deepEqual(problems({ page_size: 500 }), []);
  assert.ok(
    problems({ pagination: { default_page_size: 100, max_page_size: 50 } }).some(
      (p) => p.field === "ui.pagination",
    ),
  );
  assert.ok(
    problems({ refresh: { list_refresh_ms: 999 } }).some(
      (p) => p.field === "ui.refresh.list_refresh_ms",
    ),
  );
  assert.ok(
    problems({ refresh: { poll_backoff_base_ms: 5000, poll_backoff_max_ms: 1000 } }).some(
      (p) => p.field === "ui.refresh",
    ),
  );
  // A page-size override above the workspace maximum is not applied.
  const defaults = mod.normalizeUiDefaults({ page_size: 10, pagination: { max_page_size: 20 } });
  const effective = mod.resolveUiDefaults(defaults, { pageSize: 300 });
  assert.equal(effective.pageSize.value, 10);
  assert.ok(effective.problems.some((p) => p.field === "override.page_size"));
});

test("ui defaults: saving merges only the [ui] subtree", () => {
  const merged = mod.mergeUiDefaults(
    {
      server: { port: 8080 },
      ui: { theme_id: "dark", extra: "kept", pagination: { max_page_size: 200, stale: 1 } },
    },
    {
      themeId: "light",
      locale: "en-GB",
      pageSize: null,
      pagination: { defaultPageSize: 20, maxPageSize: null },
      refresh: { listRefreshMs: 2000, pollBackoffBaseMs: null, pollBackoffMaxMs: null },
    },
  );
  assert.deepEqual(merged.server, { port: 8080 });
  assert.equal(merged.ui.theme_id, "light");
  assert.equal(merged.ui.locale, "en-GB");
  assert.equal("page_size" in merged.ui, false, "a cleared field is removed");
  assert.deepEqual(
    merged.ui.pagination,
    { stale: 1, default_page_size: 20 },
    "the cleared max is removed; unknown keys survive",
  );
  assert.equal(merged.ui.extra, "kept", "unknown keys survive");
  assert.deepEqual(merged.ui.refresh, { list_refresh_ms: 2000 });
});

/* ── View pins ─────────────────────────────────────────────────────────── */

test("the provider-key input is a write-only password field that clears before submit", () => {
  assert.match(section, /type="password"/);
  assert.match(section, /autoComplete="new-password"/);
  const clearAt = section.indexOf('setKeyInput("");');
  const sendAt = section.indexOf("await addProviderKey");
  assert.ok(clearAt >= 0, "submit must clear the key input");
  assert.ok(sendAt > clearAt, "the input must clear before the key is sent");
  // No state setter ever receives the secret, and nothing persists it.
  assert.doesNotMatch(section, /set[A-Za-z]+\([^)]*\bsecret\b/);
  assert.doesNotMatch(section, /localStorage|sessionStorage/);
  assert.doesNotMatch(section, /receipt\.key/);
  assert.match(section, /never shown again/);
});

test("the save control is dirty-only and sends the loaded version", () => {
  assert.match(
    section,
    /const dirty = parsed\.ok && entry\?\.hasValue === true && !configValuesEqual\(parsed\.value, baseline\)/,
  );
  assert.match(section, /disabled=\{!parsed\.ok \|\| !dirty \|\| saving\}/);
  assert.match(section, /saveRuntimeConfigSection\(sectionId, parsed\.value, version\)/);
  assert.match(section, /configSaveFailure\(err\)/);
});

test("the view states loading, unavailable and not-reported honestly", () => {
  assert.match(section, /Loading runtime configuration/);
  assert.match(section, /UnavailableNotice/);
  assert.match(section, /reason=\{read\.reason\}/);
  assert.match(section, /errMsg\(err\)/);
  assert.match(section, /not reported/);
  assert.match(section, /Reload from disk/);
});

test("the settings surface exposes [ui], [ui.pagination] and [ui.refresh] with bounds", () => {
  assert.match(section, /function UiDefaultsCard/);
  assert.match(section, /normalizeUiDefaults/);
  assert.match(section, /uiDefaultsProblems/);
  assert.match(section, /resolveUiDefaults/);
  assert.match(section, /mergeUiDefaults/);
  assert.match(section, /"ui\.theme"/);
  assert.match(section, /"ui\.locale"/);
  assert.match(section, /"ui\.page_size"/);
  assert.match(section, /min=\{UI_PAGE_SIZE_MIN\}/);
  assert.match(section, /max=\{UI_PAGE_SIZE_MAX\}/);
  assert.match(section, /min=\{UI_REFRESH_MIN_MS\}/);
  assert.match(section, /saveRuntimeConfigSection\(\s*"workspace_settings"/);
});

test("a Remove acts on the displayed key list's provider, and the dialog names it", () => {
  // After loading A's keys, editing the provider field to B made Remove delete
  // B's key. The displayed list (loadedFor) is the authority, and the captured
  // pending row carries it so a later edit cannot repoint the delete.
  assert.match(section, /if \(!loadedFor \|\| removing !== null\) return;/);
  assert.match(section, /setPendingRemove\(\{ provider: loadedFor, ref \}\)/);
  assert.match(section, /const \{ provider: id, ref \} = pendingRemove;/);
  assert.match(section, /deleteProviderKey\(id, ref\)/);
  assert.match(
    section,
    /Remove provider key \$\{pendingRemove\?\.ref \?\? ""\} from \$\{pendingRemove\?\.provider \?\? "this provider"\}\?/,
  );
  assert.doesNotMatch(section, /deleteProviderKey\(providerId/);
});

test("the workspace registry carries the runtime-config view", () => {
  const registry = read("../../src/lib/workspace-view.ts");
  const sectionLoaders = read("../../src/lib/workspace-registry.ts");
  assert.match(registry, /id: "runtime-config"/);
  assert.match(sectionLoaders, /import\("@\/components\/sections\/RuntimeConfigSection"\)/);
  assert.match(registry, /tabOrder: 42/);
  // Existing ids stay stable when a view is added.
  for (const id of ["settings", "mods", "reliability"]) {
    assert.match(registry, new RegExp(`id: "${id}"`));
  }
});

/* ── Unsaved text is named, and never discarded silently ────────────────── */

test("invalid editor JSON is never labelled 'In sync with the Gateway'", () => {
  // `dirty` is false when the text does not parse, so the old status line
  // claimed the editor matched the Gateway while it held invalid JSON.
  assert.match(section, /!parsed\.ok\s*\?\s*"Invalid JSON — this text is not saved"/);
  assert.match(section, /: dirty\s*\?\s*"Unsaved changes"/);
  assert.match(section, /: "In sync with the Gateway"/);
});

test("a stored-but-not-applied save shows the server's note instead of 'In sync'", () => {
  // The PUT answers `applied:false` plus a note when the row is durable but
  // the live snapshot has not been reloaded; the editor must say so.
  assert.match(section, /applied === false/);
  assert.match(section, /Stored, not applied: \$\{serverNote/);
  assert.match(section, /setApplied\(next\.applied\)/);
  assert.match(section, /setServerNote\(next\.note\)/);
  assert.match(section, /data-save-status=/);
});

test("a reload that did not apply shows the Gateway's own reason", () => {
  assert.match(section, /result\.applied === false/);
  assert.match(section, /setReloadError\(\s*result\.reason \?\?/);
  assert.doesNotMatch(section, /Check the server log for the rejection reason/);
});

test("reload from disk confirms before discarding unsaved editor text", () => {
  // Each editor reports its own unsaved state to the page.
  assert.match(
    section,
    /const onDirtyChange = useCallback\(\(id: string, unsaved: boolean\) => \{/,
  );
  assert.match(
    section,
    /const unsavedCount = Object\.values\(unsavedSections\)\.filter\(Boolean\)\.length;/,
  );
  // The header button only reloads directly when nothing would be lost.
  assert.match(section, /if \(unsavedCount > 0\) setConfirmReload\(true\);/);
  assert.match(section, /else void reloadFromDisk\(\);/);
  assert.match(section, /title="Reload from disk and discard unsaved edits\?"/);
  assert.match(section, /confirmLabel="Discard and reload"/);
  // The editors report and clear their own entries.
  assert.match(section, /onDirtyChange\?\.\(sectionId, unsaved\);/);
  assert.match(section, /return \(\) => onDirtyChange\?\.\(sectionId, false\);/);
  // Invalid JSON still counts as text a reload would discard.
  assert.match(
    section,
    /const unsaved =\s*entry\?\.hasValue === true && \(parsed\.ok \? !configValuesEqual\(parsed\.value, baseline\) : true\);/,
  );
});
