// kanban-save-ordering.test.mjs — a save that writes fields and stage must not
// move with the version read before the field write.
//
// D-41: Save task PATCHed the card's fields (a write that returns the row) and
// then moved it with the version the board had read earlier. If the row had
// moved on, the move was refused with 409 while the card stayed in its old
// stage, so the operator's edit looked lost. The patch response carries the
// row's current version, so the move must send that.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl, stubUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const kanban = await import(
  moduleUrl("kanban", {
    stubs: {
      "./http": httpUrl,
      "./sse-channel": stubUrl("export function subscribeSseChannel() { return () => {}; }"),
    },
  }),
);
const { setHttpHandler } = await import(httpUrl);

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);

test("the card update returns the row's current version", async () => {
  setHttpHandler(async (path, method, payload) => {
    assert.equal(method, "PATCH");
    assert.equal(path, "/plugins/phoenix.kanban.core/v1/cards/card-1");
    assert.deepEqual(payload, { title: "renamed" });
    return {
      id: "card-1",
      title: "renamed",
      status: "blocked",
      column_id: "blocked",
      updated_at: "2026-12-17T15:15:27.325854600Z",
    };
  });

  const row = await kanban.updatePluginCard("card-1", { title: "renamed" });
  assert.equal(
    row.version,
    "2026-12-17T15:15:27.325854600Z",
    "the move after a patch needs the version the patch returned",
  );
});

test("a save that changes both fields and stage moves with the post-patch version", () => {
  assert.match(
    component,
    /patchedVersion = patched\.version/,
    "the version returned by the field patch is what the move must use",
  );
  assert.match(
    component,
    /moveOnServer\(\s*existing,\s*next\.status,\s*`[^`]*`,\s*patchedVersion,\s*\)/,
    "the move must not fall back to the version read before the patch",
  );
});
