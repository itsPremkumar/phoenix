// view-retention.test.mjs - every workspace view is retained, none deleted.
//
// `frontend/src/lib/workspace-view.ts` is the single workspace-view registry.
// A shell or design-system change may add a view, but deleting one silently
// removes a surface the operator relies on. `RETAINED_VIEW_IDS` is the full id
// list at the time this guard was written; removing a view on purpose must
// update the list in the same review, so the deletion is explicit instead of
// incidental.
//
// node --test tests/unit/view-retention.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const VIEW_SRC = read("../../src/lib/workspace-view.ts");

// Every id the registry declared when this guard was added, in registry order.
const RETAINED_VIEW_IDS = [
  "overview", "chat", "warroom", "deliberation", "bots", "company", "messages",
  "peers", "external-alpha", "kanban", "runs", "run-inspector", "files",
  "scheduled", "subagents", "skills", "memory", "projects", "dashboard",
  "agents", "vitals", "team", "channels", "workforce", "system", "integration",
  "settings", "workflows", "forge", "supervisor", "protocols", "apex",
  "intelligence", "execution-modes", "harness-lab", "proactive", "utilities",
  "runtime-config", "completion", "mods", "sentinel", "effects", "reliability",
];

function loadWorkspaceView() {
  const source = ts.transpileModule(VIEW_SRC, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "module", "require", source)(exports, { exports }, () => ({}));
  return exports;
}

/** Registry entry chunks from the source: [{ id, chunk }] in source order. */
function registryEntries() {
  const from = VIEW_SRC.indexOf("export const VIEW_REGISTRY");
  assert.notEqual(from, -1, "workspace-view.ts must export VIEW_REGISTRY");
  const to = VIEW_SRC.indexOf("] as const", from);
  assert.notEqual(to, -1, "VIEW_REGISTRY must be an as-const array");
  const block = VIEW_SRC.slice(from, to);
  const chunks = [...block.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g)];
  return chunks.map((m) => ({ id: m[1], chunk: m[2] }));
}

test("the registry keeps every retained view id", () => {
  const ids = registryEntries().map((entry) => entry.id);
  for (const id of RETAINED_VIEW_IDS) {
    assert.ok(
      ids.includes(id),
      `workspace view "${id}" is missing from VIEW_REGISTRY: views are retained, not deleted`,
    );
  }
});

test("the registry declares no duplicate view ids", () => {
  const seen = new Set();
  for (const { id } of registryEntries()) {
    assert.ok(!seen.has(id), `workspace view "${id}" is declared more than once`);
    seen.add(id);
  }
});

test("every registry entry declares label, icon, blurb and category", () => {
  const entries = registryEntries();
  assert.ok(entries.length > 0, "VIEW_REGISTRY must declare at least one entry");
  const categories = new Set(["core", "collaboration", "operations", "system"]);
  for (const { id, chunk } of entries) {
    assert.match(chunk, /\blabel: "[^"]+"/, `${id} declares no label`);
    assert.match(chunk, /\bicon: [A-Z][A-Za-z]+/, `${id} declares no icon component`);
    assert.match(chunk, /\bblurb: "[^"]+"/, `${id} declares no blurb`);
    const category = chunk.match(/\bcategory: "([a-z]+)"/);
    assert.ok(category, `${id} declares no category`);
    assert.ok(categories.has(category[1]), `${id} declares unknown category "${category[1]}"`);
  }
});

test("at least one registry entry is primary", () => {
  const primaries = registryEntries().filter(({ chunk }) => /\bisPrimary: true\b/.test(chunk));
  assert.ok(primaries.length > 0, "the registry must keep at least one isPrimary: true view");
});

test("the registry module exports isWorkspaceView, workspaceViewUrl and workspaceViewUrlFor", () => {
  const view = loadWorkspaceView();
  for (const name of ["isWorkspaceView", "workspaceViewUrl", "workspaceViewUrlFor"]) {
    assert.equal(typeof view[name], "function", `workspace-view.ts must export ${name}`);
  }
});
