// chat-experience.test.mjs - the pure helpers behind the chat chrome.
//
// These decisions used to live inline in ChatView/ThreadSidebar/BotWorkspaceRail
// where only a browser could exercise them. They are pure (or take storage as an
// argument), so this suite drives them directly - no server, no browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const source = ts.transpileModule(read("../../src/lib/chat-experience.ts"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
const exports = {};
new Function("exports", "module", source)(exports, { exports });

// ---------------------------------------------------------------------------
// Inspector tab + URL parameter
// ---------------------------------------------------------------------------

const TABS = ["conversation", "files", "tasks", "knowledge", "agent"];

test("an inspector tab is accepted only when the catalog declares it", () => {
  assert.equal(exports.parseInspectorTab("files", TABS), "files");
  assert.equal(exports.parseInspectorTab("agent", TABS), "agent");
  assert.equal(exports.parseInspectorTab("retired-panel", TABS), null);
  assert.equal(exports.parseInspectorTab("", TABS), null);
  assert.equal(exports.parseInspectorTab(null, TABS), null);
  assert.equal(exports.parseInspectorTab("Files", TABS), null, "ids are case-sensitive");
});

test("Alt+1..5 selects a tab and every other chord is left alone", () => {
  const chord = (overrides) => ({
    altKey: true,
    ctrlKey: false,
    metaKey: false,
    shiftKey: false,
    key: "1",
    ...overrides,
  });
  assert.equal(exports.inspectorShortcutTab(chord({}), 5), 0);
  assert.equal(exports.inspectorShortcutTab(chord({ key: "5" }), 5), 4);
  assert.equal(exports.inspectorShortcutTab(chord({ key: "6" }), 5), null, "past the last tab");
  assert.equal(exports.inspectorShortcutTab(chord({ key: "0" }), 5), null);
  assert.equal(exports.inspectorShortcutTab(chord({ key: "a" }), 5), null);
  assert.equal(exports.inspectorShortcutTab(chord({ ctrlKey: true }), 5), null);
  assert.equal(exports.inspectorShortcutTab(chord({ shiftKey: true }), 5), null);
  assert.equal(exports.inspectorShortcutTab(chord({ altKey: false }), 5), null);
});

// ---------------------------------------------------------------------------
// Age grouping
// ---------------------------------------------------------------------------

const at = (iso) => ({ thread_id: iso, updated_at: iso });

// Local-time fixtures: grouping is by the operator's calendar day, so a UTC
// literal would land in a different bucket depending on the test machine's
// timezone (23:00Z is already "today" in IST).
const local = (day, hour) => new Date(2026, 11, day, hour).toISOString();

test("conversations group into Today, Yesterday and Earlier", () => {
  const now = new Date(2026, 11, 16, 15, 0, 0);
  const groups = exports.groupThreadsByAge(
    [
      at(local(16, 14)),
      at(local(16, 1)),
      at(local(15, 23)),
      at(local(14, 9)),
      at("2026-11-01T09:00:00Z"),
    ],
    now,
  );
  assert.deepEqual(
    groups.map((group) => group.label),
    ["Today", "Yesterday", "Earlier"],
  );
  assert.deepEqual(
    groups.map((group) => group.items.length),
    [2, 1, 2],
  );
  // Order inside a group is the input order.
  assert.deepEqual(
    groups[0].items.map((thread) => thread.thread_id),
    [local(16, 14), local(16, 1)],
  );
});

test("empty age groups are omitted, and a missing date is not 'today'", () => {
  const now = new Date(2026, 11, 16, 12, 0, 0);
  const groups = exports.groupThreadsByAge(
    [{ thread_id: "undated" }, { thread_id: "dated", created_at: local(16, 8) }],
    now,
  );
  assert.deepEqual(
    groups.map((group) => group.id),
    ["today", "earlier"],
  );
  assert.deepEqual(
    groups[1].items.map((thread) => thread.thread_id),
    ["undated"],
  );
  assert.deepEqual(exports.groupThreadsByAge([], now), []);
});

test("an unparseable timestamp falls to Earlier instead of claiming now", () => {
  const groups = exports.groupThreadsByAge(
    [{ thread_id: "bad", updated_at: "not-a-date" }],
    new Date(2026, 11, 16, 12, 0, 0),
  );
  assert.deepEqual(
    groups.map((group) => group.id),
    ["earlier"],
  );
});

// ---------------------------------------------------------------------------
// Filters + pins
// ---------------------------------------------------------------------------

const threads = [
  { thread_id: "a" },
  { thread_id: "b", projectId: "p1" },
  { thread_id: "c", projectId: "p2" },
];

test("the roster filter narrows to pinned or project conversations", () => {
  assert.deepEqual(exports.filterRosterThreads(threads, "all", ["b"]), threads);
  assert.deepEqual(
    exports.filterRosterThreads(threads, "pinned", ["b", "gone"]).map((t) => t.thread_id),
    ["b"],
  );
  assert.deepEqual(
    exports.filterRosterThreads(threads, "projects", []).map((t) => t.thread_id),
    ["b", "c"],
  );
});

test("a pin toggles on and off without disturbing the other pins", () => {
  assert.deepEqual(exports.togglePinnedThread(["a"], "b"), ["a", "b"]);
  assert.deepEqual(exports.togglePinnedThread(["a", "b"], "a"), ["b"]);
  assert.deepEqual(exports.togglePinnedThread([], "a"), ["a"]);
});

function memoryStorage(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem: (key) => (data.has(key) ? data.get(key) : null),
    setItem: (key, value) => void data.set(key, value),
    removeItem: (key) => void data.delete(key),
  };
}

test("pins round-trip through storage and a corrupt entry reads as none", () => {
  const storage = memoryStorage();
  assert.deepEqual(exports.readPinnedThreads(storage), []);
  assert.equal(exports.writePinnedThreads(storage, ["a", "b"]), true);
  assert.deepEqual(exports.readPinnedThreads(storage), ["a", "b"]);
  assert.deepEqual(
    exports.readPinnedThreads(memoryStorage({ [exports.PINNED_THREADS_KEY]: "{not json" })),
    [],
  );
  assert.deepEqual(
    exports.readPinnedThreads(memoryStorage({ [exports.PINNED_THREADS_KEY]: '["ok", 4, ""]' })),
    ["ok"],
    "non-string entries are dropped, not rendered as pins",
  );
  assert.deepEqual(exports.readPinnedThreads(null), []);
});

test("a refused pin write is reported instead of pretending it saved", () => {
  const refusing = {
    getItem: () => null,
    setItem: () => {
      throw new Error("quota");
    },
    removeItem: () => {},
  };
  assert.equal(exports.writePinnedThreads(refusing, ["a"]), false);
  assert.equal(exports.writePinnedThreads(null, ["a"]), false);
});

// ---------------------------------------------------------------------------
// Drafts
// ---------------------------------------------------------------------------

test("a draft is saved per conversation, and an empty draft clears it", () => {
  const storage = memoryStorage();
  assert.equal(exports.writeThreadDraft(storage, "t1", "hello"), true);
  assert.equal(exports.writeThreadDraft(storage, "t2", "other"), true);
  assert.equal(exports.readThreadDraft(storage, "t1"), "hello");
  assert.equal(exports.readThreadDraft(storage, "t2"), "other");
  assert.equal(exports.readThreadDraft(storage, "missing"), "");
  assert.equal(exports.writeThreadDraft(storage, "t1", ""), true);
  assert.equal(exports.readThreadDraft(storage, "t1"), "");
  assert.equal(
    storage.data.has(exports.threadDraftKey("t1")),
    false,
    "clearing removes the key rather than storing an empty string",
  );
  assert.equal(exports.readThreadDraft(null, "t1"), "");
});

test("a refused draft write is reported", () => {
  const refusing = {
    getItem: () => null,
    setItem: () => {
      throw new Error("quota");
    },
    removeItem: () => {},
  };
  assert.equal(exports.writeThreadDraft(refusing, "t1", "hello"), false);
});

// ---------------------------------------------------------------------------
// Grow-on-scroll
// ---------------------------------------------------------------------------

test("grow-on-scroll steps by one page and clamps to the total", () => {
  assert.equal(exports.nextGrowCount(6, 20, 6), 12);
  assert.equal(exports.nextGrowCount(18, 20, 6), 20);
  assert.equal(exports.nextGrowCount(20, 20, 6), 20);
  assert.equal(exports.nextGrowCount(0, 0, 6), 0, "no rows means no phantom row");
  assert.equal(exports.nextGrowCount(2, 10, 0), 3, "a zero step still moves forward");
});
