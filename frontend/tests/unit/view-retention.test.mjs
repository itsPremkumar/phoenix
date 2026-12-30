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
import { instantiateCommonJsSource } from "../support/transitive-import-stubs.mjs";
import { parseWorkspaceViewRegistry } from "../support/workspace-view-test-support.mjs";
import { EXPECTED_WORKSPACE_VIEW_IDS as RETAINED_VIEW_IDS } from "./workspace-view-ids.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const VIEW_SRC = read("../../src/lib/workspace-view.ts");

const { registryEntries } = parseWorkspaceViewRegistry(VIEW_SRC);

test("the registry keeps every retained view id", () => {
  const ids = registryEntries.map((entry) => entry.id);
  for (const id of RETAINED_VIEW_IDS) {
    assert.ok(
      ids.includes(id),
      `workspace view "${id}" is missing from VIEW_REGISTRY: views are retained, not deleted`,
    );
  }
});

test("the registry declares no duplicate view ids", () => {
  const seen = new Set();
  for (const { id } of registryEntries) {
    assert.ok(!seen.has(id), `workspace view "${id}" is declared more than once`);
    seen.add(id);
  }
});

test("every registry entry declares label, icon, blurb and category", () => {
  const entries = registryEntries;
  assert.ok(entries.length > 0, "VIEW_REGISTRY must declare at least one entry");
  const categories = new Set(["core", "collaboration", "operations", "system"]);
  for (const { id, chunk } of entries) {
    assert.match(chunk, /\blabel: "[^"]+"/, `${id} declares no label`);
    assert.match(chunk, /\bicon: [A-Z][A-Za-z]+/, `${id} declares no icon component`);
    assert.match(chunk, /\bblurb:\s*"[^"]+"/, `${id} declares no blurb`);
    const category = chunk.match(/\bcategory: "([a-z]+)"/);
    assert.ok(category, `${id} declares no category`);
    assert.ok(categories.has(category[1]), `${id} declares unknown category "${category[1]}"`);
  }
});

test("at least one registry entry is primary", () => {
  const primaries = registryEntries.filter(({ chunk }) => /\bisPrimary: true\b/.test(chunk));
  assert.ok(primaries.length > 0, "the registry must keep at least one isPrimary: true view");
});

test("the registry module exports isWorkspaceView, workspaceViewUrl and workspaceViewUrlFor", () => {
  const view = instantiateCommonJsSource(VIEW_SRC, { "lucide-react": {} });
  for (const name of ["isWorkspaceView", "workspaceViewUrl", "workspaceViewUrlFor"]) {
    assert.equal(typeof view[name], "function", `workspace-view.ts must export ${name}`);
  }
});
