// kanban-blocked-reason.test.mjs — the reason an operator gives for blocking
// a card must reach the server row, not stay in the local mirror.
//
// D-39: the editor collected the reason and the board kept it in
// `ui.kanban_cards`, but `GET .../cards?board_id=default` still returned
// `blocked_reason: null` after Save task. The plugin's card update (PATCH) and
// move routes have no blocked-reason field and silently ignore one, while the
// plugin's full-card sync route does persist the field. These tests pin the
// write path, the read-back into the board, and the no-op case.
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

const CARD_PATH = "/plugins/phoenix.kanban.core/v1/cards/card-1";
const SYNC_PATH = "/plugins/phoenix.kanban.core/v1/sync";

const serverCard = (over = {}) => ({
  id: "card-1",
  title: "Blocked card",
  description: null,
  status: "blocked",
  column_id: "blocked",
  priority: "medium",
  assignee: null,
  project_id: null,
  project_name: null,
  dependencies: [],
  files: [],
  progress: null,
  deadline: null,
  blocked_reason: null,
  evidence: null,
  tests: null,
  history: [],
  attachments: [],
  estimate_hours: null,
  time_spent_seconds: 0,
  work_sessions: [],
  server_id: null,
  company_id: null,
  created_at: "2026-12-17T09:00:00Z",
  updated_at: "2026-12-17T09:00:00Z",
  ...over,
});

test("saving a blocked reason writes it to the card's server row", async () => {
  const calls = [];
  setHttpHandler(async (path, method, payload) => {
    calls.push({ path, method, payload });
    if (method === "GET" && path === CARD_PATH) return serverCard();
    if (method === "POST" && path === SYNC_PATH) return { status: "synced", count: 1 };
    throw new Error(`unexpected ${method} ${path}`);
  });

  await kanban.saveCardBlockedReason("card-1", "default", "sweep probe: dependency pending");

  const sync = calls.find((call) => call.path === SYNC_PATH);
  assert.ok(sync, "the reason must be sent to the server");
  assert.equal(sync.method, "POST");
  assert.equal(sync.payload.board_id, "default");
  assert.equal(sync.payload.cards.length, 1);
  assert.equal(sync.payload.cards[0].id, "card-1");
  assert.equal(
    sync.payload.cards[0].blocked_reason,
    "sweep probe: dependency pending",
    "the operator's reason is the field the plugin stores",
  );
  assert.ok(
    !calls.some((call) => call.method === "PATCH"),
    "the card update route silently drops blocked_reason, so it is not the write path",
  );
});

test("an unchanged blocked reason is not written again", async () => {
  const calls = [];
  setHttpHandler(async (path, method) => {
    calls.push({ path, method });
    if (method === "GET" && path === CARD_PATH) {
      return serverCard({ blocked_reason: "already stored" });
    }
    throw new Error(`unexpected ${method} ${path}`);
  });

  await kanban.saveCardBlockedReason("card-1", "default", "already stored");

  assert.equal(
    calls.filter((call) => call.method === "POST").length,
    0,
    "an idempotent save must not rewrite the whole card",
  );
});

test("the server's stored blocked reason is read back onto the matching card", () => {
  const cards = [
    { id: "mirror", serverId: "company-a::TASK-1", blockedReason: "" },
    { id: "local-only", serverId: null, blockedReason: "kept locally" },
  ];
  const merged = kanban.applyServerBlockedReasons(cards, [
    { id: "TASK-1", cardId: "TASK-1", blockedReason: "dependency pending" },
  ]);

  assert.equal(merged[0].blockedReason, "dependency pending");
  assert.equal(merged[1].blockedReason, "kept locally");
});

test("a full card row's empty reason clears the mirror", () => {
  const cards = [{ id: "mirror", serverId: "TASK-1", blockedReason: "old reason" }];
  const merged = kanban.applyServerBlockedReasons(cards, [
    // The canonical card-store row is the whole stored card, and the
    // full-card sync route can write (and clear) blocked_reason on it.
    { id: "TASK-1", cardId: "TASK-1", source: "kanban", blockedReason: null },
  ]);

  assert.equal(
    merged[0].blockedReason,
    "",
    "an authoritative empty reason must reach the mirror, not be treated as missing",
  );
});

test("a row that cannot express the blocked reason leaves the mirror's text alone", () => {
  const cards = [{ id: "mirror", serverId: "TASK-1", blockedReason: "kept" }];
  const merged = kanban.applyServerBlockedReasons(cards, [
    // The transitional aggregate may not expose the field at all, so an
    // empty value there is "unknown", not evidence of a clear.
    { id: "TASK-1", cardId: "TASK-1", source: "legacy", blockedReason: null },
  ]);

  assert.equal(merged[0].blockedReason, "kept");
});

test("a listed card carries the server's blocked reason", async () => {
  setHttpHandler(async (path, method) => {
    assert.equal(method, "GET");
    assert.equal(path, "/plugins/phoenix.kanban.core/v1/cards?board_id=default");
    return { cards: [serverCard({ blocked_reason: "waiting on keys" })] };
  });

  const [row] = await kanban.listPluginKanbanCards("default");
  assert.equal(row.blockedReason, "waiting on keys");
});
