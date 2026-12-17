// kanban-w5-board.test.mjs - the Board view's four open defects.
//
//   1. the live pill said an open-ended "Connecting" instead of a measured
//      handshake state;
//   2. card keys churned under live sync, so rows remounted and selection,
//      drag and automation lost their target;
//   3. the editor's stage control had to be a standard keyboard control and
//      its move had to persist;
//   4. the legacy aggregate and the plugin store could name one card twice.
//
// The identity/readout/merge helpers are the real `src/lib/kanban.ts`, driven
// directly. The component assertions read the shipped source, the same way the
// other KanbanSection suites pin wiring that a pure helper cannot prove.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  controllableHttpStubUrl,
  moduleUrl,
  stubUrl,
} from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const sseUrl = stubUrl("export function subscribeSseChannel() { return () => {}; }");
const kanban = await import(
  moduleUrl("kanban", { stubs: { "./http": httpUrl, "./sse-channel": sseUrl } })
);

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);

/** A KanbanTask row with only the fields a test cares about spelled out. */
const task = (over = {}) => ({
  id: "t",
  cardId: null,
  boardId: null,
  version: null,
  source: "legacy",
  title: "t",
  status: "todo",
  assignee: "",
  description: "",
  createdAt: null,
  updatedAt: null,
  priority: null,
  result: null,
  estimateHours: null,
  timeSpentSeconds: 0,
  openSessionFor: null,
  dependencies: [],
  history: [],
  ...over,
});

/* ------------------------------------------------ 1. measured handshake */

test("the live pill names its target and measures the attempt", () => {
  const fresh = kanban.describeBoardStream(
    "connecting",
    0,
    "the Default board's live stream",
  );
  assert.match(fresh.label, /Connecting/);
  assert.match(fresh.label, /0s/, "the attempt's age is visible, not implied");
  assert.equal(fresh.overdue, false);
  assert.equal(fresh.retry, false);
  assert.match(
    fresh.detail,
    /Default board's live stream/,
    "the tooltip says what it is connecting to",
  );
});

test("before the first attempt the pill says Polling, not Connecting", () => {
  const idle = kanban.describeBoardStream("offline", null);
  assert.equal(idle.label, "Polling");
  assert.equal(idle.overdue, false);
  assert.equal(idle.retry, false);
});

test("the documented window turns Connecting into an honest not-connected state with retry", () => {
  const justBefore = kanban.describeBoardStream(
    "connecting",
    kanban.LIVE_CONNECT_WINDOW_MS - 1,
  );
  assert.equal(justBefore.overdue, false, "one millisecond early is still trying");
  assert.equal(justBefore.retry, false);

  // The helper reports offline between its own reconnect attempts; the
  // measurement must survive that, not reset to zero on every error.
  const atWindow = kanban.describeBoardStream(
    "offline",
    kanban.LIVE_CONNECT_WINDOW_MS,
  );
  assert.equal(atWindow.overdue, true);
  assert.equal(atWindow.retry, true, "a retry stays available");
  assert.doesNotMatch(atWindow.label, /Connecting/, "it stops claiming to connect");
  assert.match(atWindow.label, /No live stream/);
  assert.match(atWindow.detail, /15s/);
});

test("a confirmed stream reads Live no matter how long it took", () => {
  const live = kanban.describeBoardStream("online", 60_000);
  assert.equal(live.label, "Live");
  assert.equal(live.overdue, false);
  assert.equal(live.retry, false);
});

test("the board wires the measured pill with a retry and never gates content on it", () => {
  assert.match(component, /describeBoardStream\(/);
  assert.match(component, /setStreamRetry/);
  assert.match(component, /aria-label="Retry the live board stream"/);
  assert.doesNotMatch(
    component,
    /streamStatus === "connecting"\s*\?\s*"Connecting"/,
    "the open-ended label is gone",
  );
  assert.doesNotMatch(
    component,
    /loading=\{[^}]*streamStatus/,
    "the board's loading state is not the stream's state",
  );
});

/* --------------------------------------------- 2. stable card identity */

test("a mirror and its plugin row share one card identity", () => {
  const mirror = { id: "m", serverId: "company-a::TASK-1" };
  const plugin = { id: "srv-TASK-1", serverId: "TASK-1" };
  assert.equal(kanban.cardIdentity(mirror), kanban.cardIdentity(plugin));

  assert.notEqual(
    kanban.cardIdentity({ id: "a", serverId: null }),
    kanban.cardIdentity({ id: "b", serverId: null }),
    "two local cards stay two cards",
  );
  assert.notEqual(
    kanban.cardIdentity({ id: "TASK-1", serverId: null }),
    kanban.cardIdentity(plugin),
    "a local card is not the server card that shares its spelling",
  );
});

test("durableCardId is the same behind every board spelling", () => {
  assert.equal(kanban.durableCardId("company-a::TASK-1"), "TASK-1");
  assert.equal(kanban.durableCardId("  company-a::TASK-1  "), "TASK-1");
  assert.equal(kanban.durableCardId("TASK-1"), "TASK-1");
});

test("dedupe keeps one row per card without dropping a source's unique cards", () => {
  const rows = [
    { id: "m", serverId: "company-a::TASK-1", title: "mirror" },
    { id: "srv-TASK-1", serverId: "TASK-1", title: "plugin" },
    { id: "local-1", serverId: null, title: "local only" },
    { id: "p2", serverId: "TASK-2", title: "plugin only" },
  ];
  const out = kanban.dedupeCardsByIdentity(rows);
  assert.deepEqual(
    out.map((row) => row.id),
    ["m", "local-1", "p2"],
    "the duplicate collapses; every distinct card from either source survives",
  );
});

test("dedupe keeps a server row and a local row that merely share a spelling", () => {
  const out = kanban.dedupeCardsByIdentity([
    { id: "half", serverId: null, title: "local half" },
    { id: "full", serverId: "TASK-9", title: "server half" },
  ]);
  assert.deepEqual(out.map((row) => row.id), ["half", "full"]);

  const unidentified = kanban.dedupeCardsByIdentity([{ id: "" }, { id: "" }]);
  assert.equal(
    unidentified.length,
    2,
    "a row with no id cannot be deduped and is not silently deleted",
  );
});

test("the board keys and labels cards by identity, not by a churning raw id", () => {
  assert.match(component, /const identity = cardIdentity\(c\)/);
  assert.match(component, /<React\.Fragment key=\{identity\}>/);
  assert.match(component, /data-card-id=\{c\.id\}/);
  assert.match(component, /data-card-key=\{identity\}/);
  assert.match(component, /data-column-id=\{col\.id\}/);
});

test("a local write updates one card instead of replacing the board with the local store", () => {
  // `saveCard`/`deleteCard` return only the locally persisted rows; using
  // their result as board state unmounted every server card until the poll.
  assert.match(component, /const applyLocalCard = \(card: Card, note\?: string\)/);
  assert.match(component, /setCards\(\(current\) => \{/);
  assert.match(component, /current\.filter\(\(c\) => cardIdentity\(c\) !== cardIdentity\(card\)\)/);
});

/* ------------------------------------------------ 3. stage control */

test("the stage control is a native, named, keyboard-operable select", () => {
  assert.match(component, /id="card-stage"/);
  assert.match(component, /name="stage"/);
  assert.match(component, /aria-label="Stage"/);
  // No hand-rolled listbox/combobox for the stage.
  assert.doesNotMatch(component, /role="combobox"/);
  assert.doesNotMatch(component, /role="listbox"/);
});

test("a stage move goes through the owner of the card's board and keeps its version", () => {
  assert.match(component, /const moveOnServer = async \(/);
  assert.match(component, /if \(card\.serverCompanyId\) \{/);
  assert.match(component, /await pushStatus\(card, to\)/);
  assert.match(component, /return movePluginKanbanCard\(/);
  assert.match(component, /card\.serverBoardId \?\? boardScope/);
  assert.match(component, /card\.serverVersion \?\? null/);
  assert.match(
    component,
    /const version = await moveOnServer\(/,
    "both the card move and the editor's save use it",
  );
  assert.match(component, /if \(version\) applyServerVersion\(/);
  assert.match(
    component,
    /cardIdentity\(item\) === cardIdentity\(card\)/,
    "the editor finds the existing card by identity, so a save cannot mint a duplicate",
  );
});

test("a move into Blocked keeps the requested stage so the reason completes it", () => {
  // The forward arrow steps through every column, and one of them is Blocked,
  // which the board refuses to enter without a reason. Opening the editor on
  // the stage the card is LEAVING discards the click: the stage select still
  // shows the old column and the reason field is not even rendered, so the
  // move the operator asked for cannot be completed from that dialog.
  assert.match(
    component,
    /setEditing\(\{ \.\.\.card, status: to \}\)/,
    "the editor opens on the stage the operator asked for",
  );
});

/* ------------------------------------------------ 4. one card source */

test("one row per durable card, with neither source's facts thrown away", () => {
  const rows = [
    task({ id: "co-a::TASK-1", cardId: "TASK-1", companyId: "co-a", boardId: "company:co-a", title: "" }),
    task({ id: "co-b::TASK-1", cardId: "TASK-1", companyId: "co-b", title: "" }),
    task({ id: "TASK-1", cardId: "TASK-1", title: "parity title", result: "parity result" }),
    task({ id: "only-parity", cardId: "only-parity" }),
    task({ id: "only-company", cardId: "only-company" }),
  ];
  const out = kanban.oneRowPerCard(rows);
  assert.deepEqual(
    out.map((row) => row.id),
    ["co-a::TASK-1", "only-parity", "only-company"],
    "the three spellings of TASK-1 are one row; cards only one source had remain",
  );
  assert.equal(out[0].title, "parity title", "the gap of the kept row is filled");
  assert.equal(out[0].result, "parity result");
  assert.equal(out[0].companyId, "co-a", "the kept row's own link is untouched");
});

test("a canonical row wins the shared fields of a duplicate legacy row", () => {
  const legacy = task({
    id: "TASK-1",
    cardId: "TASK-1",
    source: "legacy",
    status: "todo",
    title: "legacy",
    companyId: "co-a",
  });
  const canonical = task({
    id: "TASK-1",
    cardId: "TASK-1",
    source: "kanban",
    status: "review",
    title: "canonical",
    version: "v2",
  });
  const [row] = kanban.oneRowPerCard([legacy, canonical]);
  assert.equal(row.source, "kanban");
  assert.equal(row.status, "review");
  assert.equal(row.title, "canonical");
  assert.equal(row.version, "v2");
  assert.equal(row.companyId, "co-a", "the legacy row's link is not dropped");
});

test("rows with no id at all are kept rather than silently discarded", () => {
  const out = kanban.oneRowPerCard([task({ id: "", cardId: "" }), task({ id: "", cardId: "" })]);
  assert.equal(out.length, 2);
});

test("the board merges the two card sources through the identity dedupe", () => {
  // The merge is still the inner step; the server's stored blocked reason is
  // applied on top of it (D-39), so the whole pipeline is pinned, not loosened.
  assert.match(
    component,
    /setCards\(\s*applyServerBlockedReasons\(\s*dedupeCardsByIdentity\(mergeServerCards\(local, server\)\),\s*server,?\s*\),\s*\)/,
  );
});
