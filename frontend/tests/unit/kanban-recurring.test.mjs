// kanban-recurring.test.mjs — the create answer is an envelope, not a definition.
//
// KAN-11: the plugin answers `POST /recurring` with `{definition: {...}}`, but
// createRecurringCard cast the whole body to RecurringCardDef and returned it,
// so every field a caller read off the "definition" (id, title, trigger) was
// undefined.
import assert from "node:assert/strict";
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

const definition = {
  id: "rec-1",
  board_id: "default",
  title: "Weekly review",
  status: "backlog",
  trigger: { schedule_type: "interval", every_seconds: 3600 },
  created_by: "operator",
};

test("createRecurringCard returns the definition, not the envelope around it", async () => {
  setHttpHandler(async (path, method, payload) => {
    assert.equal(method, "POST");
    assert.match(path, /\/recurring\?board_id=default$/);
    assert.equal(payload.title, "Weekly review");
    return { definition };
  });

  const created = await kanban.createRecurringCard("default", {
    title: "Weekly review",
    everySeconds: 3600,
  });

  assert.equal(created.id, "rec-1", "the caller gets the definition's id");
  assert.equal(created.title, "Weekly review");
  assert.deepEqual(created.trigger, definition.trigger);
  assert.equal(
    created.definition,
    undefined,
    "the envelope is unwrapped, not returned as if it were the card",
  );
});

test("an answer without a definition is a failure, not a half-empty card", async () => {
  setHttpHandler(async () => ({ status: "created" }));

  await assert.rejects(
    () => kanban.createRecurringCard("default", { title: "x", everySeconds: 60 }),
    /definition/,
  );
});
