// kanban-board.test.mjs — the local<->server board merge must not lose cards.
//
// The project kanban is local-first: cards created in the UI live in
// localStorage with serverId === null, and only server-owned cards carry a
// serverId. mergeServerCards() runs on every KanbanSection load whenever the
// company board is reachable, so a keying mistake there silently deletes the
// user's own cards (and only while the server is up, because the failure branch
// takes the untouched `local` array).
//
// Pure Node test (node --test src/lib/kanban-board.test.mjs): transpiles
// kanban.ts and kanban-board.ts and rewrites their imports to data: URLs so no
// network, localStorage or browser runs.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

// kanban.ts -> ./http (the real module, via the shared loader's built-in
// rewrite); kanban-board.ts -> that kanban.ts. The SSE lifecycle helper is
// inert here: this suite never subscribes.
const kanbanUrl = moduleUrl("kanban", {
  stubs: { "./sse-channel": stubUrl("export function subscribeSseChannel() { return () => {}; }") },
});
const board = await import(moduleUrl("kanban-board", { stubs: { "./kanban": kanbanUrl } }));

const serverTask = (id, over = {}) => ({
  id,
  title: `server ${id}`,
  status: "ready",
  assignee: "",
  description: "",
  ...over,
});

const localCard = (id, over = {}) => ({
  ...board.emptyCard(),
  id,
  title: `local ${id}`,
  serverId: null,
  ...over,
});

test("mergeServerCards keeps every local-only card when the server board is reachable", () => {
  const local = [localCard("a"), localCard("b"), localCard("c")];
  const merged = board.mergeServerCards(local, [serverTask("srv-1")]);

  const kept = merged.filter((c) => c.serverId === null).map((c) => c.id);
  assert.deepEqual(
    kept,
    ["a", "b", "c"],
    "local cards have no serverId, so they are not mirrors and must all survive the merge",
  );
  assert.equal(merged.length, 4, "3 local cards + 1 server card");
});

test("mergeServerCards keeps local-only cards even when the server board is empty", () => {
  const local = [localCard("a"), localCard("b")];
  const merged = board.mergeServerCards(local, []);

  assert.deepEqual(
    merged.map((c) => c.id),
    ["a", "b"],
    "an empty server board must not collapse the local board to one card",
  );
});

test("mergeServerCards still drops a mirror whose server card disappeared", () => {
  const local = [localCard("keep"), localCard("gone", { serverId: "srv-gone" })];
  const merged = board.mergeServerCards(local, []);

  assert.deepEqual(
    merged.map((c) => c.id),
    ["keep"],
    "a local mirror of a server card the server no longer lists is dropped",
  );
});

test("mergeServerCards reuses the local mirror for a server card and keeps its own fields", () => {
  const local = [localCard("m", { serverId: "srv-1", title: "edited locally", agent: null })];
  const merged = board.mergeServerCards(local, [serverTask("srv-1", { assignee: "scout" })]);

  assert.equal(merged.length, 1);
  assert.equal(merged[0].id, "m", "the local mirror is reused, not duplicated as srv-srv-1");
  assert.equal(merged[0].title, "edited locally", "local edits win");
  assert.equal(merged[0].agent, "scout", "a null local assignee adopts the server's");
});

test("mergeServerCards does not confuse two local-only cards that share a serverId of ''", () => {
  // The regression itself: serverId was coerced to "" for every local card and
  // all of them landed on one Map key.
  const local = [
    { ...board.emptyCard(), id: "x", title: "x", serverId: "" },
    { ...board.emptyCard(), id: "y", title: "y", serverId: "" },
  ];
  const merged = board.mergeServerCards(local, [serverTask("srv-1")]);
  assert.deepEqual(
    merged.filter((c) => !c.serverId).map((c) => c.id),
    ["x", "y"],
  );
});

test("mergeServerCards is idempotent across repeated syncs", () => {
  const local = [localCard("a"), localCard("b")];
  const server = [serverTask("srv-1")];

  const once = board.mergeServerCards(local, server);
  const twice = board.mergeServerCards(once, server);
  const thrice = board.mergeServerCards(twice, server);

  assert.deepEqual(once.map((c) => c.id).sort(), ["a", "b", "srv-srv-1"]);
  assert.deepEqual(
    twice.map((c) => c.id).sort(),
    once.map((c) => c.id).sort(),
    "syncing again must not delete anything",
  );
  assert.deepEqual(
    thrice.map((c) => c.id).sort(),
    once.map((c) => c.id).sort(),
    "a board that is re-synced on every load must converge, not decay",
  );
});

test("company board mirrors retain the company owner and namespace duplicate task ids", () => {
  const mirrored = board.mergeServerCards(
    [],
    [
      serverTask("company-a::TASK-1", {
        companyId: "company-a",
        status: "in_review",
        priority: "high",
      }),
      serverTask("company-b::TASK-1", {
        companyId: "company-b",
        status: "blocked",
        priority: "critical",
      }),
    ],
  );

  assert.equal(mirrored.length, 2);
  assert.deepEqual(
    mirrored.map((card) => card.serverCompanyId),
    ["company-a", "company-b"],
  );
  assert.deepEqual(
    mirrored.map((card) => card.status),
    ["review", "blocked"],
  );
  assert.deepEqual(
    mirrored.map((card) => card.priority),
    ["high", "urgent"],
  );
});

test("a mirror pairs with its server row by durable identity, not by raw spelling", () => {
  // The board names one card several ways: the plugin store uses the bare task
  // id, the transitional company aggregate prefixes it `<company>::<task>`, and
  // a mirror keeps whichever spelling it was written with. The component
  // already dedupes with cardIdentity (the durable id), so the merge must pair
  // the same way. A raw-spelling key silently drops the mirror and replaces the
  // card with a fresh row: the operator's fields are lost, and so is the
  // version the move path sends back as `expected_updated_at`.
  const local = [
    localCard("m", {
      serverId: "company-a::TASK-1",
      title: "edited locally",
      deadline: "2026-06-01",
      serverVersion: "v1",
    }),
  ];
  const merged = board.mergeServerCards(local, [
    serverTask("TASK-1", { status: "review", boardId: "default", version: "v2" }),
  ]);

  assert.equal(merged.length, 1, "one durable card, not a mirror plus a fresh row");
  assert.equal(merged[0].id, "m", "the mirror is reused");
  assert.equal(merged[0].title, "edited locally", "the operator's fields survive");
  assert.equal(merged[0].deadline, "2026-06-01");
  assert.equal(
    merged[0].serverId,
    "TASK-1",
    "the row's canonical spelling is what the move call addresses",
  );
  assert.equal(merged[0].serverBoardId, "default");
  assert.equal(merged[0].serverVersion, "v2", "the move sends the row's version back");
});

/* ── KAN-3: a cleared value is a value ────────────────────────────────────── */

test("a server-cleared dependency list and a stopped timer win the merge", () => {
  const local = [
    localCard("m", {
      serverId: "srv-1",
      dependencies: ["a", "b"],
      openSessionFor: "human",
    }),
  ];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "kanban", dependencies: [], openSessionFor: null }),
  ]);

  assert.deepEqual(
    merged[0].dependencies,
    [],
    "an empty list from the owner is 'cleared', not 'keep the old one'",
  );
  assert.equal(
    merged[0].openSessionFor,
    null,
    "a null timer from the owner is 'stopped', not 'keep the old one'",
  );
});

test("an aggregate row that does not model the timer keeps the local one", () => {
  // The transitional aggregate carries no timer or dependency data at all;
  // its null/[] mean "not reported", so they must not clear a real value.
  const local = [
    localCard("m", {
      serverId: "srv-1",
      dependencies: ["a"],
      openSessionFor: "human",
    }),
  ];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "legacy", dependencies: [], openSessionFor: null }),
  ]);

  assert.deepEqual(merged[0].dependencies, ["a"]);
  assert.equal(merged[0].openSessionFor, "human");
});

/* ── KAN-5: the mirror carries every field the card model has ────────────── */

test("a server card is mirrored with its progress, deadline, evidence, tests, files and acceptance", () => {
  const [card] = board.mergeServerCards(
    [],
    [
      serverTask("srv-9", {
        source: "kanban",
        progress: 40,
        deadline: "2026-06-01",
        evidence: "commit abc123",
        tests: "42 passed",
        files: ["a.ts", "b.ts"],
        acceptance: "reviewed and tested",
      }),
    ],
  );

  assert.equal(card.progress, 40);
  assert.equal(card.deadline, "2026-06-01");
  assert.equal(card.evidence, "commit abc123");
  assert.equal(card.tests, "42 passed");
  assert.deepEqual(card.files, ["a.ts", "b.ts"]);
  assert.equal(card.acceptance, "reviewed and tested");
});

test("an existing mirror adopts the server's content fields on the next sync", () => {
  const local = [
    localCard("m", {
      serverId: "srv-1",
      progress: null,
      deadline: "",
      evidence: "",
      tests: "",
      files: [],
      acceptance: "",
    }),
  ];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", {
      source: "kanban",
      progress: 75,
      deadline: "2026-07-01",
      evidence: "log",
      tests: "green",
      files: ["x.rs"],
      acceptance: "ship it",
    }),
  ]);

  assert.equal(merged[0].progress, 75);
  assert.equal(merged[0].deadline, "2026-07-01");
  assert.equal(merged[0].evidence, "log");
  assert.equal(merged[0].tests, "green");
  assert.deepEqual(merged[0].files, ["x.rs"]);
  assert.equal(merged[0].acceptance, "ship it");
});

/* ── V-5: a canonical row's clear is a value for every field it models ────── */

test("a canonical server row's empty file list clears the local one", () => {
  const local = [localCard("m", { serverId: "srv-1", files: ["old.ts"] })];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "kanban", files: [] }),
  ]);

  assert.deepEqual(
    merged[0].files,
    [],
    "an empty list from the owner is 'cleared', not 'keep the old one'",
  );
});

test("a canonical server row's null deadline clears the local one", () => {
  const local = [localCard("m", { serverId: "srv-1", deadline: "2026-06-01" })];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "kanban", deadline: null }),
  ]);

  assert.equal(merged[0].deadline, "", "the card contract spells 'none' as an empty string");
});

test("a canonical server row's null evidence clears the local one", () => {
  const local = [localCard("m", { serverId: "srv-1", evidence: "old evidence" })];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "kanban", evidence: null }),
  ]);

  assert.equal(merged[0].evidence, "");
});

test("a canonical server row's null tests clears the local one", () => {
  const local = [localCard("m", { serverId: "srv-1", tests: "old tests" })];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", { source: "kanban", tests: null }),
  ]);

  assert.equal(merged[0].tests, "");
});

test("a canonical server row's null progress, acceptance and estimate clear the local ones", () => {
  const local = [
    localCard("m", {
      serverId: "srv-1",
      progress: 40,
      acceptance: "old acceptance",
      estimateHours: 8,
    }),
  ];
  const merged = board.mergeServerCards(local, [
    serverTask("srv-1", {
      source: "kanban",
      progress: null,
      acceptance: null,
      estimateHours: null,
    }),
  ]);

  assert.equal(merged[0].progress, null, "no recorded progress is not 40");
  assert.equal(merged[0].acceptance, "");
  assert.equal(merged[0].estimateHours, null);
});

test("an aggregate row that does not model the content fields keeps the local values", () => {
  // The transitional aggregate carries no content fields at all: its absent
  // values mean "not reported", so they must not clear real ones.
  const local = [
    localCard("m", {
      serverId: "srv-1",
      files: ["keep.ts"],
      deadline: "2026-06-01",
      evidence: "keep evidence",
      tests: "keep tests",
      progress: 40,
      acceptance: "keep acceptance",
      estimateHours: 8,
    }),
  ];
  const merged = board.mergeServerCards(local, [serverTask("srv-1", { source: "legacy" })]);

  assert.deepEqual(merged[0].files, ["keep.ts"]);
  assert.equal(merged[0].deadline, "2026-06-01");
  assert.equal(merged[0].evidence, "keep evidence");
  assert.equal(merged[0].tests, "keep tests");
  assert.equal(merged[0].progress, 40);
  assert.equal(merged[0].acceptance, "keep acceptance");
  assert.equal(merged[0].estimateHours, 8);
});
