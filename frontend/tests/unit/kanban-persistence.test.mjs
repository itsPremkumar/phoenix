// kanban-persistence.test.mjs — the board's preference store must not lie.
//
// UX-8: a failed preference write was swallowed (`.catch(() => {})`) and the
// optimistic card stayed on screen as if it had been saved.
// UX-9: a failed hydrate returned the in-memory default, which looks exactly
// like an empty board.
// UX-12: a card persisted as `ready` (the old spelling of `todo`) was counted
// in the totals but matched no column, so it was invisible on the board.
//
// kanban-board.ts reads and writes SurrealDB preferences through dynamic
// imports; commonJsModule evaluates it as CommonJS, where those become
// require() calls the test can serve, so the real module logic runs.
import assert from "node:assert/strict";
import test from "node:test";
import { commonJsModule } from "../support/test-modules.mjs";

const kanbanStub = {
  listKanbanTasks: async () => [],
  moveKanbanTask: async () => null,
  durableCardId: (id) => {
    const trimmed = String(id).trim();
    const marker = trimmed.lastIndexOf("::");
    return marker >= 0 ? trimmed.slice(marker + 2).trim() : trimmed;
  },
};

/** One fresh kanban-board instance over the given preference stub. */
function loadBoard(preferences) {
  return commonJsModule("kanban-board", {
    require: { "./kanban": kanbanStub, "./preferences": preferences },
  });
}

const noWrite = { writeServerPreference: async () => {} };

test("a failed hydrate reports the failure and keeps the board it had", async () => {
  const stored = {
    readServerPreference: async () => ({
      ok: true,
      value: { cards: [{ id: "a", title: "kept", status: "todo" }] },
    }),
    ...noWrite,
  };
  const board = loadBoard(stored);
  await board.hydrateKanbanCards();

  const reasons = [];
  stored.readServerPreference = async () => ({ ok: false, reason: "the store is down" });
  const cards = await board.hydrateKanbanCards((reason) => reasons.push(reason));

  assert.deepEqual(reasons, ["the store is down"], "the failure is reported, not hidden");
  assert.deepEqual(
    cards.map((card) => card.id),
    ["a"],
    "a failed read is not an empty board",
  );
});

test("a failed hydrate does not look like an empty board on first load either", async () => {
  const reasons = [];
  const board = loadBoard({
    readServerPreference: async () => ({ ok: false, reason: "the store is down" }),
    ...noWrite,
  });

  await board.hydrateKanbanCards((reason) => reasons.push(reason));
  assert.equal(reasons.length, 1, "the board can say the read failed instead of showing nothing");
});

test("a card stored with the old ready spelling is shown in a column", async () => {
  const board = loadBoard({
    readServerPreference: async () => ({
      ok: true,
      value: { cards: [{ id: "a", title: "old card", status: "ready" }] },
    }),
    ...noWrite,
  });

  const [card] = await board.hydrateKanbanCards();
  assert.equal(card.status, "todo", "`ready` and `todo` are one column; it must not match none");
});

test("a failed preference write is reported and the optimistic card does not stay", async () => {
  const failures = [];
  const board = loadBoard({
    readServerPreference: async () => ({ ok: true, value: null }),
    writeServerPreference: async (_namespace, _payload, rollback) => {
      // The real writer rolls the store back before rejecting.
      rollback?.();
      throw new Error("the store refused the write");
    },
  });

  board.saveCard({ ...board.emptyCard(), id: "c1", title: "optimistic" }, "created", (reason) =>
    failures.push(reason),
  );
  // The write goes through a dynamic import; let its microtasks run.
  await new Promise((resolve) => setTimeout(resolve, 0));

  assert.deepEqual(failures, ["the store refused the write"], "the failure is not swallowed");
  assert.equal(
    board.loadCards().some((card) => card.id === "c1"),
    false,
    "the card that was never persisted is rolled back",
  );
});
