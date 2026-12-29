// workspace-view-registry.test.mjs — one registry owns every view id.
//
// Before Wave 7.1 the same 42 ids were hand-listed in four places: the
// `WorkspaceView` union in NavTabs.tsx, `WORKSPACE_VIEW_IDS` in
// lib/workspace-view.ts, the `WORKSPACE_TABS` rows in NavTabs.tsx, and the
// dynamic imports + render ternary in ChatView.tsx. Every hand copy drifted:
// `run-inspector` and `reliability` each shipped with a tab and a render case
// while the routable list still said the view did not exist, so `?view=<id>`
// silently fell back to `chat`.
//
// The canonical premise now: `lib/workspace-view.ts` exports the metadata
// registry (`VIEW_REGISTRY` + derived `VIEW_IDS` / `WORKSPACE_VIEW_IDS` /
// `WorkspaceView`) and `lib/workspace-registry.ts` owns the lazy section
// loaders (`SECTION_LOADERS`). NavTabs derives its tabs from the metadata
// registry and ChatView derives its section components (and its generic
// render branch) from the loader registry. If a future edit re-introduces a
// hand list in either component, this suite fails.
//
// node --test tests/unit/workspace-view-registry.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { instantiateCommonJsSource } from "../support/transitive-import-stubs.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const VIEW_SRC = read("../../src/lib/workspace-view.ts");
const LOADER_SRC = read("../../src/lib/workspace-registry.ts");
const NAV_SRC = read("../../src/components/NavTabs.tsx");
const CHAT_SRC = read("../../src/components/chat/WorkspaceSections.tsx");

// The exact 43 ids, in registry (formerly NavTabs union) order. Hardcoded on
// purpose: a registry entry added or dropped silently must fail here even if
// every derived list agrees with itself.
const EXPECTED_REGISTRY_ORDER = [
  "overview",
  "chat",
  "warroom",
  "deliberation",
  "bots",
  "company",
  "messages",
  "peers",
  "external-alpha",
  "kanban",
  "runs",
  "run-inspector",
  "files",
  "scheduled",
  "subagents",
  "skills",
  "memory",
  "projects",
  "dashboard",
  "agents",
  "vitals",
  "team",
  "channels",
  "workforce",
  "system",
  "integration",
  "settings",
  "workflows",
  "forge",
  "supervisor",
  "protocols",
  "apex",
  "intelligence",
  "execution-modes",
  "harness-lab",
  "proactive",
  "utilities",
  "runtime-config",
  "completion",
  "mods",
  "sentinel",
  "effects",
  "reliability",
];

// The tab order WORKSPACE_TABS carried before the derivation: the primary row
// first in click order, then the More Views menu top to bottom.
const EXPECTED_TAB_ORDER = [
  "overview",
  "chat",
  "warroom",
  "deliberation",
  "bots",
  "projects",
  "company",
  "kanban",
  "messages",
  "peers",
  "external-alpha",
  "dashboard",
  "team",
  "workforce",
  "channels",
  "runs",
  "run-inspector",
  "files",
  "scheduled",
  "subagents",
  "skills",
  "memory",
  "agents",
  "workflows",
  "proactive",
  "utilities",
  "execution-modes",
  "forge",
  "vitals",
  "system",
  "integration",
  "supervisor",
  "protocols",
  "apex",
  "reliability",
  "intelligence",
  "sentinel",
  "effects",
  "harness-lab",
  "completion",
  "mods",
  "settings",
  "runtime-config",
];

/** Registry entry chunks from the source: [{ id, chunk }] in source order. */
function registryEntries() {
  const from = VIEW_SRC.indexOf("export const VIEW_REGISTRY");
  assert.notEqual(from, -1, "workspace-view.ts must export VIEW_REGISTRY");
  const to = VIEW_SRC.indexOf("] as const", from);
  assert.notEqual(to, -1, "VIEW_REGISTRY must be an as-const array");
  const block = VIEW_SRC.slice(from, to);
  const chunks = [
    ...block.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g),
  ];
  return chunks.map((m) => ({ id: m[1], chunk: m[2] }));
}

test("the registry holds exactly the 43 known view ids, with no duplicates", () => {
  const entries = registryEntries();
  assert.equal(entries.length, 43, `expected 43 registry entries, found ${entries.length}`);
  assert.deepEqual(
    entries.map((e) => e.id),
    EXPECTED_REGISTRY_ORDER,
    "registry source order changed (this order is the former union order)",
  );
});

test("VIEW_IDS and WORKSPACE_VIEW_IDS derive from the registry ids", () => {
  const view = instantiateCommonJsSource(read("../../src/lib/workspace-view.ts"), {
    "lucide-react": {},
  });
  assert.ok(Array.isArray(view.VIEW_IDS), "VIEW_IDS must be exported");
  assert.deepEqual([...view.VIEW_IDS], EXPECTED_REGISTRY_ORDER);
  assert.deepEqual(
    [...view.WORKSPACE_VIEW_IDS].sort(),
    [...EXPECTED_REGISTRY_ORDER].sort(),
    "WORKSPACE_VIEW_IDS (compatibility export) must name the same set",
  );
  assert.deepEqual(
    view.VIEW_REGISTRY.map((e) => e.id),
    EXPECTED_REGISTRY_ORDER,
    "the runtime registry ids disagree with the source registry",
  );
});

test("the NavTabs union agrees with the registry ids as sets", () => {
  // The union NavTabs used to hand-declare. After the derivation NavTabs
  // re-exports the type from lib/workspace-view, so the ids it resolves to
  // are the registry ids by construction; this pins that the re-export is
  // really there and that no competing hand union crept back in.
  const handUnion = NAV_SRC.match(/export type WorkspaceView =([\s\S]*?);/);
  if (handUnion) {
    const unionIds = [...handUnion[1].matchAll(/"([a-z][a-z-]*)"/g)].map((m) => m[1]);
    assert.deepEqual(
      [...unionIds].sort(),
      [...EXPECTED_REGISTRY_ORDER].sort(),
      "NavTabs hand union drifted from the registry",
    );
  } else {
    assert.match(
      NAV_SRC,
      /export type \{[^}]*WorkspaceView[^}]*\} from "@\/lib\/workspace-view"/,
      "NavTabs must re-export WorkspaceView from the registry module",
    );
  }
});

test("every registry entry carries label, icon, blurb, category and a tab seat", () => {
  const view = instantiateCommonJsSource(read("../../src/lib/workspace-view.ts"), {
    "lucide-react": {},
  });
  const categories = new Set(["core", "collaboration", "operations", "system"]);
  const tabOrders = new Set();
  let primaries = 0;
  for (const entry of view.VIEW_REGISTRY) {
    assert.ok(entry.label?.length > 0, `${entry.id} has no label`);
    assert.ok(entry.blurb?.length > 0, `${entry.id} has no blurb`);
    assert.ok(categories.has(entry.category), `${entry.id} has unknown category ${entry.category}`);
    assert.equal(typeof entry.tabOrder, "number", `${entry.id} has no tabOrder`);
    assert.ok(!tabOrders.has(entry.tabOrder), `duplicate tabOrder ${entry.tabOrder}`);
    tabOrders.add(entry.tabOrder);
    if (entry.isPrimary) primaries += 1;
  }
  assert.deepEqual(
    [...tabOrders].sort((a, b) => a - b),
    Array.from({ length: 43 }, (_, i) => i),
    "tabOrder must be a permutation of 0..41",
  );
  assert.equal(primaries, 10, "the primary tab row must keep its 10 tabs");
  for (const { id, chunk } of registryEntries()) {
    assert.match(chunk, /\bicon: [A-Z][A-Za-z]+/, `${id} declares no icon component`);
  }
});

test("tabOrder preserves the historical WORKSPACE_TABS display order", () => {
  const view = instantiateCommonJsSource(read("../../src/lib/workspace-view.ts"), {
    "lucide-react": {},
  });
  const byTab = [...view.VIEW_REGISTRY].sort((a, b) => a.tabOrder - b.tabOrder).map((e) => e.id);
  assert.deepEqual(byTab, EXPECTED_TAB_ORDER);
});

test("NavTabs derives WORKSPACE_TABS from the registry instead of hand-listing ids", () => {
  assert.match(
    NAV_SRC,
    /WORKSPACE_TABS[\s\S]{0,200}?VIEW_REGISTRY/,
    "WORKSPACE_TABS must be derived from VIEW_REGISTRY",
  );
  assert.doesNotMatch(
    NAV_SRC,
    /\{\s*id: "[a-z-]+"[,\s}]/,
    "a hand-written tab row reappeared in NavTabs",
  );
});

test("ChatView derives its section components from the registry loaders", () => {
  assert.match(CHAT_SRC, /VIEW_REGISTRY/, "ChatView must iterate the metadata registry");
  assert.match(CHAT_SRC, /SECTION_LOADERS/, "ChatView must read the section loader registry");
  assert.match(
    CHAT_SRC,
    /SECTION_COMPONENTS/,
    "ChatView must keep a registry-derived component map",
  );
  assert.doesNotMatch(
    CHAT_SRC,
    /dynamic\(\s*\(\) =>\s*import\("@\/components\/sections\//,
    "ChatView must not hand-write section dynamic imports any more",
  );
});

test("the section loaders cover exactly the 42 non-chat views", () => {
  const loaders = [
    ...LOADER_SRC.matchAll(
      /^\s+"?([a-z][a-z-]*)"?: \(\) => import\("@\/components\/sections\/([A-Za-z]+)"\)\.then\(\(m\) => \(\{ default: m\.([A-Za-z]+) \}\)\),$/gm,
    ),
  ].map((m) => ({ id: m[1], module: m[2], exported: m[3] }));
  assert.equal(loaders.length, 42, `expected 42 section loaders, found ${loaders.length}`);
  assert.deepEqual(
    loaders.map((l) => l.id),
    EXPECTED_REGISTRY_ORDER.filter((id) => id !== "chat"),
    "loader coverage and order drifted from the registry ids",
  );
  for (const { id, module, exported } of loaders) {
    assert.equal(exported, module, `${id} loader must default-export ${module}`);
  }
  assert.equal(
    new Set(loaders.map((l) => l.module)).size,
    42,
    "each non-chat view loads exactly one distinct section module",
  );
  // The split's invariant: the metadata/helper module imports no section, so
  // it cannot sit in a section's import cycle again.
  assert.doesNotMatch(
    VIEW_SRC,
    /components\/sections\//,
    "workspace-view.ts must not import a section - the loader registry owns that",
  );
});

test("bespoke views keep a render branch in ChatView; generic views render via the map", () => {
  // Views whose sections take live props/state stay explicit branches, fed by
  // the registry component map. Every other view must reach the generic
  // registry branch, so none of them may keep a hand-written render case that
  // could drift from its loader.
  for (const id of ["overview", "bots", "messages", "kanban", "company", "projects", "settings"]) {
    assert.match(CHAT_SRC, new RegExp(`view === "${id}"`), `${id} keeps its bespoke branch`);
  }
  assert.match(
    CHAT_SRC,
    /<RegistrySection id=\{view\}/,
    "generic views render through RegistrySection",
  );
});
