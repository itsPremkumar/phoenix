// integration.test.mjs — `lib/integration.ts` against the real Gateway contract,
// plus the wiring-badge honesty inversion that used to paint an all-clear.
//
// THE DEFECT
// ----------
// `IntegrationSection` rendered `no unwired entries` in GREEN whenever
// `health.unwired.length === 0`, without ever consulting `manifest_found`.
// The Gateway reports `unwired: []` precisely when it could NOT read the
// manifest (backend/Dockerfile:80; backend/tests/
// test_feature_manifest_deployment.py:9 both pin `coverage: {}` and
// `unwired: []` for a deployment with no `contracts/`). So a deployment where
// nothing was ever diffed showed the same badge as one where everything was
// checked and found wired — a fabricated all-clear, which is the exact thing
// `frontend/AGENTS.md` non-negotiable #1 forbids.
//
// These tests are REAL, not structural:
//
//  * `UnwiredBadge` is server-rendered through `react-dom/server` and the
//    assertions run against emitted markup (visible wording + the actual
//    Tailwind class `Badge` maps each tone to) — not a source-code regex.
//  * The client assertions load the real `integration.ts` behind a `./http`
//    shim, so they pin the route, the verb, and the envelope normalisation.
//
// Node test (node --test src/lib/*.test.mjs): transpiles the TS/TSX with the
// local `typescript` and rewires specifiers to data:/file: URLs. The render
// graph is five modules with `api-client.ts` as the leaf, so every dependency
// is enumerated explicitly rather than resolved lazily.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import ts from "typescript";
import { commonJsModule } from "../support/test-modules.mjs";
import { relativeLibImports, requireStub, rewriteLibImports } from "../support/transitive-import-stubs.mjs";

const require = createRequire(import.meta.url);
const here = (relative) => fileURLToPath(new URL(relative, import.meta.url));
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, ...extra },
  }).outputText;
/** Import a module that has ALREADY been wrapped in a data: URL by the caller. */
const loadUrl = (url) => import(url);

/**
 * Point `react` / `react/jsx-runtime` at the real packages on disk, and the
 * `@/lib/a11y` alias at no-op hooks. Server-rendered section tests do not
 * exercise focus/scroll effects, and Node cannot resolve a path alias from
 * inside a `data:` specifier — without this the whole file dies with
 * ERR_UNSUPPORTED_RESOLVE_REQUEST before a single assertion runs.
 */
const A11Y_URL = toDataUrl(
  "export function useFocusTrap() {} export function useScrollLock() {}",
);
// The owned notice timer is a React hook; a static render harness never
// exercises its clearing, so a no-op stub keeps the import resolvable.
const USE_NOTICE_URL = toDataUrl(
  "export function useNoticeTimer(setNotice) { return { flash: (m) => setNotice(m), clear: () => setNotice(null) }; }",
);
// ui.tsx renders the shared tab pill from primitives/Tabs; this harness does
// not exercise the strip, so the import only has to resolve.
const TABS_URL = toDataUrl(
  "export const TAB_FOCUS = ''; export const TAB_DISABLED = ''; export function TabCount(props) { return props.count; }",
);
const reactRewrites = (code) =>
  code
    .replace(/from "react\/jsx-runtime"/g, `from "${resolveUrl("react/jsx-runtime")}"`)
    .replace(/from "react"/g, `from "${resolveUrl("react")}"`)
    .replace(/from "@\/lib\/a11y"/g, `from "${A11Y_URL}"`)
    .replace(/from "@\/lib\/use-notice"/g, `from "${USE_NOTICE_URL}"`)
    .replace(/from "\.\/primitives\/Tabs"/g, `from "${TABS_URL}"`);

/* ── The render graph, leaf first ─────────────────────────────────────────── */

const apiUrl = toDataUrl(transpile(read("../../src/lib/api-client.ts")));
const httpUrl = toDataUrl(transpile(read("../../src/lib/http.ts")).replace(/from "\.\/api-client"/g, `from "${apiUrl}"`));
const integrationUrl = toDataUrl(
  rewriteLibImports(transpile(read("../../src/lib/integration.ts")), { "./http": httpUrl }),
);
const uiUrl = toDataUrl(reactRewrites(transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })));
// The page now opens with the shared patterns. Their own behaviour suite is
// page-patterns.test.mjs; this harness stubs the slots the page uses and keeps
// StateBoundary's real state ordering so a rendered panel still shows
// loading/error/ready truthfully.
const patternsUrl = toDataUrl(`
const el = (type, props) => ({ $$typeof: Symbol.for("react.transitional.element"), type, key: null, ref: null, props, _owner: null });
const slot = (key, value) => el("div", { key, children: value });
export function PageHeader(props) {
  return el("header", { "data-stub": "page-header", children: [slot("title", props.title), slot("description", props.description), slot("actions", props.actions), slot("tabs", props.tabs)] });
}
export function PageTabs(props) {
  return el("div", {
    role: "tablist",
    "aria-label": props["aria-label"],
    "data-items": props.items.map((item) => item.label).join("|"),
    "data-value": props.value,
    children: props.items.map((item) => el("button", { key: item.id, type: "button", role: "tab", "aria-selected": item.id === props.value, children: item.label })),
  });
}
export function SettingsCard(props) {
  return el("section", { "data-stub": "settings-card", children: [slot("title", props.title), slot("description", props.description), slot("body", props.children), slot("footer", props.footer)] });
}
export function SettingsRow(props) {
  return el("div", { "data-stub": "settings-row", children: [slot("label", props.label), slot("description", props.description), slot("control", props.children)] });
}
export function StateBoundary(props) {
  if (props.error !== null && props.error !== undefined) return el("div", { role: "alert", "data-state": "error", children: props.error });
  if (props.loading) return el("div", { "data-state": "loading", "aria-busy": "true", children: props.skeleton ?? null });
  if (props.empty) return el("div", { "data-state": "empty", children: props.emptyState ?? null });
  return el("div", { "data-state": "ready", children: props.children });
}
`);
const sectionUrl = toDataUrl(
  reactRewrites(transpile(read("../../src/components/sections/IntegrationSection.tsx"), { jsx: ts.JsxEmit.ReactJSX }))
    .replace(/from "@\/components\/ui"/g, `from "${uiUrl}"`)
    .replace(/from "@\/components\/patterns"/g, `from "${patternsUrl}"`)
    .replace(/from "@\/lib\/integration"/g, `from "${integrationUrl}"`)
    .replace(/from "@\/lib\/http"/g, `from "${httpUrl}"`)
    .replace(/from "lucide-react"/g,
      `from "${pathToFileURL(here("../../node_modules/lucide-react/dist/esm/lucide-react.js")).href}"`),
);

const { UnwiredBadge, PluginInventoryRows, IntegrationSection } = await loadUrl(sectionUrl);
const { createElement } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

const render = (props) => renderToStaticMarkup(createElement(UnwiredBadge, props));

// `assert.match`/`doesNotMatch` require a RegExp, so these are compiled rather
// than passed as substrings. Each pattern is the exact literal class fragment
// `Badge` emits for its tone, so the matching meaning is unchanged.
/** The class `Badge` maps tone="green" to (ui.tsx:123). */
const GREEN = /text-emerald-700/;
/** tone="amber" (ui.tsx:125). */
const AMBER = /text-amber-600/;
/** tone falls through to the neutral default (ui.tsx:136). */
const NEUTRAL = /bg-muted text-muted-foreground/;

/* ══ 1. A missing manifest must never render an all-clear ═══════════════════ */

test("an unreadable manifest does not claim there are no unwired entries", () => {
  const markup = render({ manifestFound: false, count: 0 });
  // The exact regression: green "no unwired entries" from `unwired: []`.
  assert.doesNotMatch(markup, />no unwired entries</, "fabricated an all-clear from a manifest that was never read");
  assert.doesNotMatch(markup, /no unwired entries/, "the claim is present at all when nothing was diffed");
  assert.doesNotMatch(markup, GREEN, "an unmeasured state is painted as success");
  assert.match(markup, />unwired unknown</, "expected the honest unknown label");
  assert.match(markup, NEUTRAL, "unknown should read as neutral, not as success");
  assert.doesNotMatch(markup, AMBER, "unknown is not a warning either — nothing went wrong, it was never measured");
});

test("an unreadable manifest never reports a count it does not have", () => {
  const markup = render({ manifestFound: false, count: 0 });
  assert.doesNotMatch(markup, /\b0 unwired\b/, "a count of zero is a measurement; none was taken");
  assert.doesNotMatch(markup, />0</, "no numeric reading should appear when the manifest is absent");
});

/* ══ 2. The green badge still means what it says when it IS measured ════════ */

test("a read manifest that is clean still earns the green badge", () => {
  const markup = render({ manifestFound: true, count: 0 });
  assert.match(markup, />no unwired entries</);
  assert.match(markup, GREEN);
  assert.doesNotMatch(markup, NEUTRAL);
});

test("a read manifest with unwired entries reports the real count in amber", () => {
  const markup = render({ manifestFound: true, count: 7 });
  assert.match(markup, />7 unwired</);
  assert.match(markup, AMBER);
  assert.doesNotMatch(markup, GREEN, "a non-zero unwired count must not look like success");
  assert.doesNotMatch(markup, />unwired unknown</, "a measured count must not be downgraded to unknown");
});

/* ══ 3. The client contract: route, verb, envelope ══════════════════════════ */

/** Transpile the real client to CJS and hand it a recording `./http`. */
function loadIntegration(getImpl) {
  const calls = [];
  // W2 added `./api-envelope` (pure scalar readers) beside `./http`. Pin the
  // import set so the network can still only be reached through the stubbed
  // `./http`, while the real envelope helpers run unchanged.
  assert.deepEqual(relativeLibImports(read("../../src/lib/integration.ts")).sort(), [
    "./api-envelope", "./http",
  ]);
  const integration = commonJsModule("integration", {
    require: requireStub({
      "./http": {
        get: (path) => {
          calls.push({ path, method: "GET" });
          return getImpl(path);
        },
      },
    }),
  });
  return { integration, calls };
}

test("fetchIntegrationHealth reads GET /ops/integration-health", async () => {
  const { integration, calls } = loadIntegration(async () => ({ manifest_found: true }));
  await integration.fetchIntegrationHealth();
  assert.deepEqual(calls, [{ path: "/ops/integration-health", method: "GET" }]);
});

test("the envelope is normalised, not passed through: capabilities sort and unwired survives", async () => {
  const body = {
    manifest_found: true,
    manifest_version: "7",
    coverage: { tools: { total: 100, wired: 90, intentionally_unwired: 8, excluded: 2 } },
    capabilities: {
      zulu: { enabled: true, kind: "engine", module: "m.z", target: "t", description: "d" },
      alpha: { enabled: false, kind: "engine", module: "m.a", target: "t", description: "d" },
    },
    unwired: ["war_room_tool"],
    generated_at: "2026-09-27T00:00:00Z",
  };
  const { integration } = loadIntegration(async () => body);
  const health = await integration.fetchIntegrationHealth();

  assert.equal(health.manifest_found, true);
  assert.deepEqual(health.coverage.tools, {
    total: 100, wired: 90, intentionally_unwired: 8, excluded: 2,
  });
  assert.deepEqual(health.unwired, ["war_room_tool"], "the unwired list must reach the UI verbatim");
  assert.deepEqual(health.capabilities.map((c) => c.id), ["alpha", "zulu"], "capabilities are sorted by id");
  assert.equal(health.capabilities_reported, true);
  assert.equal(health.coverage_reported, true, "a coverage block was sent");
  // absent optional `error` stays absent, never coerced to a string
  assert.equal(health.capabilities[0].error, undefined);
});

test("degraded reads keep manifest_found=false rather than defaulting to a clean state", async () => {
  // No manifest at all: the whole payload is absent/false. The mapping must
  // preserve that so the badge layer can tell the difference.
  const { integration } = loadIntegration(async () => ({}));
  const health = await integration.fetchIntegrationHealth();
  assert.equal(health.manifest_found, false, "a missing manifest_found must not default to true");
  assert.deepEqual(health.unwired, [], "an absent unwired list is [] — it is the badge layer's job to refuse the green");
  assert.deepEqual(health.coverage, {}, "coverage stays empty; it must not be invented");
});

test("the Rust host's plugin rows are mapped, and an unreported manifest is null, not false", async () => {
  const body = {
    data: [
      {
        plugin: "phoenix.memory.retrieval",
        state: "Active",
        category: "memory.retrieval",
        dependencies: ["phoenix.memory.core"],
        capabilities: ["memory.retrieval"],
        requested_permissions: ["services.register"],
        granted_permissions: ["services.register"],
        failure_reason: null,
      },
      {
        plugin: "phoenix.broken",
        state: "Failed",
        category: null,
        dependencies: [],
        capabilities: [],
        requested_permissions: [],
        granted_permissions: [],
        failure_reason: "required service was not registered",
      },
    ],
  };
  const { integration } = loadIntegration(async () => body);
  const health = await integration.fetchIntegrationHealth();
  assert.deepEqual(health.plugins, [
    {
      plugin: "phoenix.memory.retrieval",
      state: "Active",
      category: "memory.retrieval",
      dependencies: ["phoenix.memory.core"],
      capabilities: ["memory.retrieval"],
      requested_permissions: ["services.register"],
      granted_permissions: ["services.register"],
      failure_reason: null,
    },
    {
      plugin: "phoenix.broken",
      state: "Failed",
      category: null,
      dependencies: [],
      capabilities: [],
      requested_permissions: [],
      granted_permissions: [],
      failure_reason: "required service was not registered",
    },
  ]);
  // The manifest block has no server source on this host: null is "not
  // reported", while false would be the claim "the manifest is missing".
  assert.equal(health.manifest_found, null);
  assert.equal(health.manifest_version, null);
  assert.equal(health.generated_at, null);
  assert.deepEqual(health.coverage, {});
  assert.equal(health.autonomy.reported, false);
  assert.equal(health.event_bus.reported, false);
  assert.equal(health.peer_network.reported, false);
  assert.deepEqual(health.capabilities, []);
  assert.equal(health.capabilities_reported, false, "no catalog was sent, so the panel must not claim an empty one");
  assert.equal(health.coverage_reported, false, "no coverage block was sent, so the tab must not count zero classes");
  assert.deepEqual(health.unwired, []);
});

test("an empty plugin row list is a measured answer; an absent one is not", async () => {
  const answered = await loadIntegration(async () => ({ data: [] })).integration.fetchIntegrationHealth();
  assert.deepEqual(answered.plugins, []);
  const absent = await loadIntegration(async () => ({})).integration.fetchIntegrationHealth();
  assert.equal(absent.plugins, null);
});

test("the unwired badge refuses a count when the manifest was not reported", () => {
  const markup = render({ manifestFound: null, count: 0 });
  assert.match(markup, />unwired unknown</);
  assert.doesNotMatch(markup, GREEN);
  assert.doesNotMatch(markup, />0</);
});

test("a capability ratio and a coverage count appear only when their block was sent", async () => {
  // The Rust host's plugin-row answer carries neither block. Rendering
  // "Capabilities 0/0 enabled" or a "(0)" tab count there claims a measurement
  // that never happened.
  const section = await loadUrl(sectionUrl);
  const unmeasured = {
    capabilities: [],
    capabilities_reported: false,
    coverage: {},
    coverage_reported: false,
  };
  assert.equal(section.capabilitySummary(unmeasured), "not reported");
  assert.equal(section.coverageTabCount(unmeasured), null);
  assert.equal(section.coverageTabCount(null), null);

  // An explicitly empty block IS a measured zero and keeps its number.
  const measuredEmpty = { ...unmeasured, capabilities_reported: true, coverage_reported: true };
  assert.equal(section.capabilitySummary(measuredEmpty), "0/0 enabled");
  assert.equal(section.coverageTabCount(measuredEmpty), 0);

  const measured = {
    ...measuredEmpty,
    capabilities: [{ enabled: true }, { enabled: false }],
    coverage: { tools: {} },
  };
  assert.equal(section.capabilitySummary(measured), "1/2 enabled");
  assert.equal(section.coverageTabCount(measured), 1);
});

test("plugin inventory reads the Rust host route and preserves lifecycle and health", async () => {
  const body = {
    data: [{
      id: "phoenix.memory.retrieval",
      version: "1.2.3",
      state: "active",
      category: { category: "memory", subcategory: "retrieval" },
      dependencies: ["phoenix.memory.core"],
      capabilities: ["memory.hybrid_retrieval"],
      requested_permissions: ["services.register"],
      granted_permissions: ["services.register"],
      failure_reason: null,
    }],
    health: [{ id: "phoenix.memory.retrieval", healthy: false, message: "index unavailable" }],
  };
  const { integration, calls } = loadIntegration(async (path) => {
    assert.equal(path, "/plugins");
    return body;
  });
  const inventory = await integration.fetchPluginInventory();
  assert.deepEqual(calls, [{ path: "/plugins", method: "GET" }]);
  assert.equal(inventory.health_reported, true);
  assert.equal(inventory.plugins[0].state, "active");
  assert.deepEqual(inventory.plugins[0].category, { category: "memory", subcategory: "retrieval" });
  assert.deepEqual(inventory.plugins[0].dependencies, ["phoenix.memory.core"]);
  assert.deepEqual(inventory.plugins[0].health, { healthy: false, message: "index unavailable" });
});

test("plugin inventory rejects a malformed success instead of presenting it as empty", async () => {
  const { integration } = loadIntegration(async () => ({}));
  await assert.rejects(integration.fetchPluginInventory(), /no plugin inventory/);
});

test("an empty health list remains unavailable when the API says no checker is configured", async () => {
  const { integration } = loadIntegration(async () => ({ data: [], health: [], health_available: false }));
  const inventory = await integration.fetchPluginInventory();
  assert.equal(inventory.health_reported, false);
});

test("plugin rows display failed activation and dependency cause without a green health claim", () => {
  const markup = renderToStaticMarkup(createElement(PluginInventoryRows, {
    inventory: {
      health_reported: true,
      plugins: [{
        id: "phoenix.memory.retrieval",
        version: "1.2.3",
        state: "failed",
        category: { category: "memory", subcategory: "retrieval" },
        dependencies: ["phoenix.memory.core"],
        capabilities: ["memory.hybrid_retrieval"],
        requested_permissions: ["services.register"],
        granted_permissions: [],
        failure_reason: "required service was not registered",
        health: null,
      }],
    },
  }));
  assert.match(markup, /phoenix\.memory\.retrieval/);
  assert.match(markup, />failed</);
  assert.match(markup, /phoenix\.memory\.core/);
  assert.match(markup, /required service was not registered/);
  assert.match(markup, /health not applicable/);
  assert.doesNotMatch(markup, />healthy</);
});

test("an active plugin without a health row is distinguished from an inactive plugin", () => {
  const markup = renderToStaticMarkup(createElement(PluginInventoryRows, {
    inventory: {
      health_reported: true,
      plugins: [{
        id: "phoenix.example.active",
        version: "1.0.0",
        state: "active",
        category: null,
        dependencies: [],
        capabilities: [],
        requested_permissions: [],
        granted_permissions: [],
        failure_reason: null,
        health: null,
      }],
    },
  }));
  assert.match(markup, /health not reported/);
  assert.doesNotMatch(markup, /health not applicable/);
});

test("an unavailable health checker is not presented as a measured empty health result", () => {
  const markup = renderToStaticMarkup(createElement(PluginInventoryRows, {
    inventory: {
      health_reported: false,
      plugins: [{
        id: "phoenix.example.active",
        version: "1.0.0",
        state: "active",
        category: null,
        dependencies: [],
        capabilities: [],
        requested_permissions: [],
        granted_permissions: [],
        failure_reason: null,
        health: null,
      }],
    },
  }));
  assert.match(markup, /health unavailable/);
  assert.doesNotMatch(markup, /health not reported/);
});

test("the existing Integration view mounts the Rust plugin inventory", () => {
  const markup = renderToStaticMarkup(createElement(IntegrationSection));
  assert.match(markup, /Plugin inventory/);
  assert.match(markup, /Backend-reported lifecycle state/);
});

test("the section opens with PageHeader and four mounted PageTabs domains", () => {
  const markup = renderToStaticMarkup(createElement(IntegrationSection));
  assert.match(markup, /data-stub="page-header"/);
  assert.match(markup, /role="tablist"/);
  assert.match(markup, /aria-label="Integration domains"/);
  // The selected domain is the first one; PageTabs emits no DOM ids, so every
  // panel names itself with the same label its tab carries.
  assert.match(markup, /data-value="coverage"/);
  for (const label of ["Manifest coverage", "Autonomy &amp; event bus", "Opt-in capabilities", "Plugins"]) {
    assert.ok(markup.includes(`role="tabpanel" aria-label="${label}"`), `missing tabpanel ${label}`);
  }
  assert.equal((markup.match(/role="tabpanel"/g) ?? []).length, 4, "every domain is mounted, hidden or not");
  // Only the first domain is visible; the other three are hidden, not unmounted.
  assert.equal((markup.match(/hidden=""/g) ?? []).length, 3);
});
