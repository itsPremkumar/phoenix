// Tests for src/lib/bounded-cache.ts - the bounded LRU record the Messages
// workspace keeps its per-room transcripts in.
//
// Transpiles the TypeScript source with the project's own compiler and
// evaluates it behind a throwing `require`, so an accidental import in the
// module is a test failure rather than a second implementation drifting beside
// it (the same contract style as messages-view.test.mjs).
//
// node --test tests/unit/bounded-cache.test.mjs

import assert from "node:assert/strict";
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, "..", "..", "src", "lib", "bounded-cache.ts"), "utf8");

const compiled = ts.transpileModule(src, {
  compilerOptions: {
    module: ts.ModuleKind.CommonJS,
    target: ts.ScriptTarget.ES2022,
  },
}).outputText;

const require = () => {
  throw new Error("bounded-cache.ts must stay dependency-free");
};
const moduleShim = { exports: {} };
new Function("require", "module", "exports", compiled)(require, moduleShim, moduleShim.exports);
const { boundedRecord, DEFAULT_ROOM_CACHE_LIMIT } = moduleShim.exports;

/** Insert one room's messages, the way the workspace does. */
const insert = (record, key, limit = DEFAULT_ROOM_CACHE_LIMIT) =>
  boundedRecord(record, key, [{ id: key }], limit);

test("DEFAULT_ROOM_CACHE_LIMIT bounds the room cache at 20", () => {
  assert.equal(DEFAULT_ROOM_CACHE_LIMIT, 20);
});

test("21 inserts at the default limit keep the newest 20 and drop the oldest", () => {
  let cache = {};
  for (let i = 0; i < 21; i += 1) cache = insert(cache, `room-${i}`);
  assert.equal(Object.keys(cache).length, 20);
  assert.equal(Object.hasOwn(cache, "room-0"), false, "the oldest entry is evicted");
  for (let i = 1; i < 21; i += 1) {
    assert.ok(Object.hasOwn(cache, `room-${i}`), `room-${i} is kept`);
  }
  assert.deepEqual(
    Object.keys(cache),
    Array.from({ length: 20 }, (_, i) => `room-${i + 1}`),
    "the record's key order is the LRU order, oldest first",
  );
});

test("touching a key keeps it: re-inserting moves it to newest and updates its value", () => {
  let cache = {};
  for (let i = 0; i < 20; i += 1) cache = insert(cache, `room-${i}`);
  cache = boundedRecord(cache, "room-0", [{ id: "room-0", content: "re-read" }], 20);
  assert.deepEqual(Object.keys(cache).slice(-1), ["room-0"], "a touch is a move to newest");
  cache = insert(cache, "room-20");
  assert.equal(
    Object.hasOwn(cache, "room-1"),
    false,
    "the true oldest entry went, not the touched one",
  );
  assert.deepEqual(cache["room-0"], [{ id: "room-0", content: "re-read" }]);
});

test("the open room, touched on selection, is never the evicted one", () => {
  // What the workspace does: selecting a room re-touches it before other
  // rooms can be read, so the room on screen is the newest entry.
  let cache = {};
  cache = insert(cache, "open", 3);
  cache = insert(cache, "b", 3);
  cache = insert(cache, "c", 3);
  cache = boundedRecord(cache, "open", [{ id: "open" }], 3);
  cache = insert(cache, "d", 3);
  assert.deepEqual(Object.keys(cache), ["c", "open", "d"]);
});

test("re-inserting the key at the limit never evicts itself", () => {
  let cache = {};
  cache = insert(cache, "a", 2);
  cache = insert(cache, "b", 2);
  cache = boundedRecord(cache, "a", [{ id: "a2" }], 2);
  assert.deepEqual(Object.keys(cache), ["b", "a"]);
  assert.deepEqual(cache["a"], [{ id: "a2" }]);
});

test("a non-positive limit keeps nothing", () => {
  assert.deepEqual(insert({ a: [{ id: "a" }] }, "b", 0), {});
});

test("the input record is not mutated", () => {
  const before = { a: [{ id: "a" }] };
  const after = boundedRecord(before, "b", [{ id: "b" }], 20);
  assert.deepEqual(before, { a: [{ id: "a" }] });
  assert.notEqual(after, before);
});

test("useMessagesWorkspace bounds its room cache and re-touches the open room", () => {
  const hook = fs.readFileSync(
    path.join(here, "..", "..", "src", "components", "messages", "useMessagesWorkspace.ts"),
    "utf8",
  );
  assert.match(hook, /from "@\/lib\/bounded-cache"/, "the hook imports the bounded cache");
  assert.match(
    hook,
    /boundedRecord\(prev, name, room\.messages, DEFAULT_ROOM_CACHE_LIMIT\)/,
    "a room read is stored through the bound",
  );
});
