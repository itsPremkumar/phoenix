// kanban-projections.test.mjs — one durable card, one id, every view.
//
// Team, Project, Company, Bot and Board views all read a work board. Before
// this slice the non-board views fanned out over company work links and the
// parity board, inventing `<company>::<task>` ids and dropping most metadata,
// so the same card was a different object depending on which screen drew it.
//
// These tests drive the real `src/lib/kanban.ts` against a recorded in-memory
// Gateway:
//   1. the fleet read is the Kanban card store, keeping canonical ids, the
//      version and the full metadata;
//   2. every view resolves the same row to the same id/version/metadata;
//   3. the transitional aggregate is a fallback only, and never renders one
//      durable card twice;
//   4. a move through one view carries the version, is visible to every view
//      after invalidation, is refused as an explicit conflict when stale, and
//      survives a client restart.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const moduleUrl = (source) =>
  `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;

// ---------------------------------------------------------------- Gateway

const gatewayUrl = moduleUrl(`
  let cards = new Map();
  let parity = new Map();
  let moves = [];
  let boardReads = [];
  let failBoard = null;
  let applied = 0;

  export function seed(state) {
    cards = new Map((state.cards ?? []).map((card) => [card.id, { ...card }]));
    parity = new Map((state.parity ?? []).map((card) => [card.id, { ...card }]));
    moves = [];
    boardReads = [];
    failBoard = state.failBoard ?? null;
    applied = 0;
  }
  export function readMoves() { return moves.map((move) => ({ ...move, payload: { ...move.payload } })); }
  export function readApplied() { return applied; }
  export function readBoardReads() { return boardReads.slice(); }
  export function cardRow(id) {
    const card = cards.get(id);
    return card ? { ...card } : null;
  }

  function conflict(message) {
    const error = new Error(message);
    error.status = 409;
    return error;
  }

  export async function get(path) {
    if (path.startsWith("/plugins/phoenix.kanban.core/v1/cards?")) {
      const board = new URLSearchParams(path.split("?")[1]).get("board_id") ?? "default";
      boardReads.push(board);
      if (failBoard !== null && (failBoard === "*" || failBoard === board)) {
        throw new Error("kanban store unavailable");
      }
      const rows = [...cards.values()].filter((card) => (card.board_id ?? "default") === board);
      return { cards: rows, tasks: rows, count: rows.length };
    }
    if (path === "/company/kanban/tasks?limit=100") {
      return { tasks: [...parity.values()] };
    }
    throw new Error("unexpected route " + path);
  }

  export async function send(path, method, payload) {
    moves.push({ path, method, payload });
    const move = /^\\/plugins\\/phoenix\\.kanban\\.core\\/v1\\/cards\\/([^/]+)\\/move$/.exec(path);
    if (move) {
      const id = decodeURIComponent(move[1]);
      const card = cards.get(id);
      if (!card) throw new Error("no card " + id);
      if (payload.expected_updated_at && payload.expected_updated_at !== card.updated_at) {
        throw conflict("card '" + id + "' changed after the expected version; re-read it and retry");
      }
      card.status = payload.new_status;
      card.column_id = payload.new_status;
      card.updated_at = new Date(Date.parse(card.updated_at) + 1000).toISOString();
      cards.set(id, card);
      applied += 1;
      return card;
    }
    const legacy = /^\\/company\\/kanban\\/tasks\\/([^/]+)\\/update$/.exec(path);
    if (legacy) {
      const id = decodeURIComponent(legacy[1]);
      const row = parity.get(id);
      if (!row) throw new Error("no parity row " + id);
      row.status = payload.new_status;
      parity.set(id, row);
      applied += 1;
      return row;
    }
    throw new Error("unexpected mutation " + path);
  }

  export function asList(value, keys = []) {
    if (Array.isArray(value)) return value;
    for (const key of keys) if (Array.isArray(value?.[key])) return value[key];
    return [];
  }
  export function pick(value, keys, fallback) {
    for (const key of keys) if (value?.[key] != null) return value[key];
    return fallback;
  }
`);

const companyUrl = moduleUrl(`
  let companies = [];
  let work = {};
  let moves = [];
  export function seed(nextCompanies, nextWork) { companies = nextCompanies; work = nextWork; moves = []; }
  export function readMoves() { return moves; }
  export async function listCompanies() { return companies; }
  export async function getCompanyWork(id) { return work[id] ?? []; }
  export async function moveWorkItem(companyId, taskId, column, expectedVersion) {
    moves.push({ companyId, taskId, column, expectedVersion });
  }
`);

// The SSE lifecycle is inert here; the variant changes the module URL so a
// "restart" re-instantiates kanban.ts while the Gateway module (and its
// durable state) stays the one instance.
const sseUrl = (variant) =>
  moduleUrl(`export function subscribeSseChannel() { return () => {}; } // ${variant}`);

function loadKanban(variant = "first") {
  const source = readFileSync(new URL("../../src/lib/kanban.ts", import.meta.url), "utf8")
    .replaceAll('from "./http"', `from "${gatewayUrl}"`)
    .replaceAll('from "./sse-channel"', `from "${sseUrl(variant)}"`)
    .replaceAll('import("./company")', `import("${companyUrl}")`);
  const js = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
  return import(moduleUrl(js));
}

const gateway = await import(gatewayUrl);
const company = await import(companyUrl);

const cardRow = (id, over = {}) => ({
  id,
  title: `card ${id}`,
  description: "the durable description",
  status: "todo",
  column_id: "todo",
  priority: "high",
  assignee: "coder",
  project_id: "p1",
  project_name: "Launch",
  company_id: "co-a",
  board_id: "company:co-a",
  dependencies: [],
  estimate_hours: 3,
  time_spent_seconds: 120,
  work_sessions: [],
  history: [{ at: "2026-12-02T09:00:00Z", text: "Card created." }],
  acceptance: "done means tested",
  deadline: "2026-12-31T00:00:00Z",
  created_at: "2026-12-01T09:00:00Z",
  updated_at: "2026-12-10T09:00:00Z",
  ...over,
});

const workItem = (taskId, over = {}) => ({
  task_id: taskId,
  board_id: "company:co-a",
  title: taskId,
  assignee_agent_handle: "coder",
  column: "todo",
  priority: "high",
  definition_of_done: ["evidence required"],
  cost_usd: null,
  cost_basis: "unmeasured",
  ...over,
});

// ------------------------------------------------------- canonical projection

test("the fleet read is the card store: canonical ids and full metadata", async () => {
  gateway.seed({
    cards: [
      cardRow("task-1"),
      cardRow("task-2", { board_id: "default", company_id: null, project_id: null }),
    ],
  });
  company.seed([{ company_id: "co-a", state: "active" }], {});
  const kanban = await loadKanban();

  const rows = await kanban.listKanbanTasks();
  assert.deepEqual(rows.map((row) => row.id).sort(), ["task-1", "task-2"]);
  const row = rows.find((entry) => entry.id === "task-1");
  assert.equal(row.source, "kanban");
  assert.equal(row.boardId, "company:co-a");
  assert.equal(row.version, "2026-12-10T09:00:00Z");
  assert.equal(row.deadline, "2026-12-31T00:00:00Z");
  assert.equal(row.acceptance, "done means tested");
  assert.equal(row.projectId, "p1");
  assert.equal(row.projectName, "Launch");
  assert.equal(row.estimateHours, 3);
  assert.equal(row.timeSpentSeconds, 120);
  assert.equal(row.companyId, "co-a");
  // The default board is read too: a personal card is not hidden by company scope.
  assert.deepEqual(gateway.readBoardReads().sort(), ["company:co-a", "default"]);
});

test("every view resolves the same card to the same id, version and metadata", async () => {
  gateway.seed({ cards: [cardRow("task-1")] });
  company.seed([{ company_id: "co-a", state: "active" }], {});
  const kanban = await loadKanban();

  const [boardView] = await kanban.listPluginKanbanCards("company:co-a");
  const [teamView] = await kanban.listKanbanTasks();
  const [projectView] = (await kanban.listKanbanTasks()).filter((row) => row.projectId === "p1");
  const [botView] = (await kanban.listKanbanTasks()).filter((row) => row.assignee === "coder");

  for (const view of [teamView, projectView, botView]) {
    assert.equal(view.id, boardView.id);
    assert.equal(view.version, boardView.version);
    assert.equal(view.title, boardView.title);
    assert.equal(view.status, boardView.status);
    assert.equal(view.assignee, boardView.assignee);
    assert.equal(view.priority, boardView.priority);
    assert.deepEqual(view.history, boardView.history);
  }
});

// ------------------------------------------------------------ fallback path

test("the aggregate is a fallback only, and never renders one durable card twice", async () => {
  gateway.seed({
    cards: [cardRow("task-1")],
    failBoard: "*",
    parity: [
      { id: "TASK-1", title: "the same durable card", status: "todo" },
      { id: "parity-2", title: "parity only", status: "review" },
    ],
  });
  company.seed(
    [
      { company_id: "co-a", state: "active" },
      { company_id: "co-b", state: "active" },
    ],
    {
      "co-a": [workItem("TASK-1")],
      "co-b": [workItem("TASK-1"), workItem("TASK-2", { board_id: "company:co-b" })],
    },
  );
  const kanban = await loadKanban();

  const rows = await kanban.listKanbanTasks();
  assert.deepEqual(
    rows.map((row) => row.id),
    ["co-a::TASK-1", "co-b::TASK-2", "parity-2"],
    "one durable card appears once, whichever path names it",
  );
  assert.equal(rows[0].source, "legacy");
  assert.equal(rows[0].cardId, "TASK-1");
  assert.equal(rows[0].boardId, "company:co-a");
});

test("a canonical read failure falls back to the aggregate instead of an empty board", async () => {
  gateway.seed({ cards: [cardRow("task-1")], failBoard: "*" });
  company.seed([{ company_id: "co-a", state: "active" }], { "co-a": [workItem("TASK-9")] });
  const kanban = await loadKanban();

  const rows = await kanban.listKanbanTasks();
  assert.deepEqual(
    rows.map((row) => row.id),
    ["co-a::TASK-9"],
  );
});

// ------------------------------------------------------------------- moves

test("a move through one view is visible in every view after invalidation", async () => {
  gateway.seed({ cards: [cardRow("task-1")] });
  company.seed([{ company_id: "co-a", state: "active" }], {});
  const kanban = await loadKanban();
  const before = (await kanban.listKanbanTasks())[0];

  await kanban.moveKanbanTask(before.id, "review", "moved from Team", {
    boardId: before.boardId,
    cardId: before.cardId,
    expectedVersion: before.version,
  });

  const sent = gateway.readMoves();
  assert.equal(sent.length, 1);
  assert.equal(
    sent[0].path,
    "/plugins/phoenix.kanban.core/v1/cards/task-1/move",
    "the card store is the owner, not the aggregate",
  );
  assert.equal(sent[0].payload.board_id, "company:co-a");
  assert.equal(sent[0].payload.expected_updated_at, "2026-12-10T09:00:00Z");

  const after = (await kanban.listKanbanTasks())[0];
  assert.equal(after.id, before.id);
  assert.equal(after.status, "review");
  assert.notEqual(after.version, before.version, "the version advances with the write");
  const [boardAfter] = await kanban.listPluginKanbanCards("company:co-a");
  assert.equal(boardAfter.status, "review");
  assert.equal(boardAfter.version, after.version);
});

test("a stale version from a second editor is an explicit conflict, one winner", async () => {
  gateway.seed({ cards: [cardRow("task-1")] });
  company.seed([{ company_id: "co-a", state: "active" }], {});
  const kanban = await loadKanban();
  const shared = (await kanban.listKanbanTasks())[0];

  await kanban.moveKanbanTask(shared.id, "in_progress", "first editor", {
    boardId: shared.boardId,
    expectedVersion: shared.version,
  });
  await assert.rejects(
    () =>
      kanban.moveKanbanTask(shared.id, "done", "second editor", {
        boardId: shared.boardId,
        expectedVersion: shared.version,
      }),
    /changed after the expected version/,
    "the loser is told to re-read, not silently overwritten",
  );

  assert.equal(gateway.readApplied(), 1, "exactly one move commits");
  assert.equal(gateway.cardRow("task-1").status, "in_progress");
});

test("a client restart reads the same durable card, not a rebuilt one", async () => {
  gateway.seed({ cards: [cardRow("task-1")] });
  company.seed([{ company_id: "co-a", state: "active" }], {});
  const first = await loadKanban("first");
  const before = (await first.listKanbanTasks())[0];
  await first.moveKanbanTask(before.id, "review", "moved before restart", {
    boardId: before.boardId,
    expectedVersion: before.version,
  });
  const moved = (await first.listKanbanTasks())[0];

  // A new module instance with no in-memory state of its own, over the same
  // Gateway: this is what the next page load (or process restart) sees.
  const restarted = await loadKanban("restarted");
  const after = (await restarted.listKanbanTasks())[0];
  assert.equal(after.id, moved.id);
  assert.equal(after.version, moved.version);
  assert.equal(after.status, "review");
});

test("a parity-board row keeps its own owner for writes", async () => {
  gateway.seed({
    cards: [],
    failBoard: "*",
    parity: [{ id: "parity-1", title: "parity card", status: "todo" }],
  });
  company.seed([], {});
  const kanban = await loadKanban();
  const [row] = await kanban.listKanbanTasks();

  await kanban.moveKanbanTask(row.id, "review", "moved", { cardId: row.cardId });
  const sent = gateway.readMoves();
  assert.equal(sent[0].path, "/company/kanban/tasks/parity-1/update");
  assert.equal(gateway.readApplied(), 1);
});
