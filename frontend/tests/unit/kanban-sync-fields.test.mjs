// kanban-sync-fields.test.mjs — Save task must persist the fields the editor
// collects, through the route that owns each one.
//
// KAN-1: Save task PATCHed title/description/assignee/priority/estimate/scope
// and dropped Deadline, Progress, Evidence, Tests, Files and Depends-on edits,
// so they stayed in the local mirror only. CardPatch accepts
// deadline/evidence/progress, dependencies have their own route, and the
// full-card sync route is the only writer for tests/files/acceptance.
//
// KAN-5: the server card model carries progress/files/tests/evidence, but the
// client projection dropped them, so a mirrored card could never show or
// round-trip them.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createKanbanTestClient, serverKanbanCard } from "../support/kanban-test-client.mjs";

const { kanban, setHttpHandler } = await createKanbanTestClient();

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);
const saveEditing = component.slice(
  component.indexOf("const saveEditing"),
  component.indexOf("const removeEditing"),
);

const CARD_PATH = "/plugins/phoenix.kanban.core/v1/cards/card-1";
const SYNC_PATH = "/plugins/phoenix.kanban.core/v1/sync";

const serverCard = serverKanbanCard;

/* ── Save task wiring ─────────────────────────────────────────────────────── */

test("Save task sends the deadline, progress and evidence edits to the update route", () => {
  assert.match(
    saveEditing,
    /deadline: next\.deadline/,
    "CardPatch accepts deadline; the editor's value must be in the body",
  );
  assert.match(
    saveEditing,
    /progress: next\.progress/,
    "CardPatch accepts progress (null clears, a number sets it)",
  );
  assert.match(saveEditing, /evidence: next\.evidence/, "CardPatch accepts evidence");
});

test("Save task writes dependencies through their own route", () => {
  assert.match(saveEditing, /setCardDependencies\(/);
});

test("Save task writes the sync-only fields through the card sync", () => {
  assert.match(saveEditing, /saveCardSyncFields\(/);
  assert.match(saveEditing, /tests: next\.tests/);
  assert.match(saveEditing, /files: next\.files/);
  assert.match(saveEditing, /acceptance: next\.acceptance/);
});

/* ── Fields the update route cannot carry ────────────────────────────────── */

test("sync-only fields are written on the card row, not through the update route", async () => {
  const calls = [];
  setHttpHandler(async (path, method, payload) => {
    calls.push({ path, method, payload });
    if (method === "GET" && path === CARD_PATH) {
      return serverCard({ tests: "old", files: ["old.ts"], acceptance: null });
    }
    if (method === "POST" && path === SYNC_PATH) return { status: "synced", count: 1 };
    throw new Error(`unexpected ${method} ${path}`);
  });

  await kanban.saveCardSyncFields("card-1", "default", {
    tests: "pytest -q -> 42 passed",
    files: ["a.ts", "b.ts"],
    acceptance: "reviewed and tested",
  });

  assert.ok(!calls.some((call) => call.method === "PATCH"), "the update route drops these fields");
  const sync = calls.find((call) => call.path === SYNC_PATH);
  assert.ok(sync, "the fields must reach the server");
  assert.equal(sync.payload.board_id, "default");
  assert.equal(sync.payload.cards.length, 1);
  assert.equal(sync.payload.cards[0].id, "card-1");
  assert.equal(sync.payload.cards[0].tests, "pytest -q -> 42 passed");
  assert.deepEqual(sync.payload.cards[0].files, ["a.ts", "b.ts"]);
  assert.equal(sync.payload.cards[0].acceptance, "reviewed and tested");
});

test("an unchanged sync-only field is not written again", async () => {
  const calls = [];
  setHttpHandler(async (path, method) => {
    calls.push({ path, method });
    if (method === "GET" && path === CARD_PATH) {
      return serverCard({ tests: "already stored", files: [] });
    }
    throw new Error(`unexpected ${method} ${path}`);
  });

  await kanban.saveCardSyncFields("card-1", "default", { tests: "already stored", files: [] });

  assert.equal(
    calls.filter((call) => call.method === "POST").length,
    0,
    "an idempotent save must not rewrite the whole card",
  );
});

/* ── The projection carries the card model's content fields ──────────────── */

test("a listed card carries progress, files, tests and evidence", async () => {
  setHttpHandler(async (path, method) => {
    assert.equal(method, "GET");
    assert.equal(path, "/plugins/phoenix.kanban.core/v1/cards?board_id=default");
    return {
      cards: [
        serverCard({
          progress: 40,
          files: ["a.ts"],
          tests: "42 passed",
          evidence: "commit abc123",
        }),
      ],
    };
  });

  const [row] = await kanban.listPluginKanbanCards("default");
  assert.equal(row.progress, 40, "progress is a real field on the card model");
  assert.deepEqual(row.files, ["a.ts"]);
  assert.equal(row.tests, "42 passed");
  assert.equal(row.evidence, "commit abc123");
});
