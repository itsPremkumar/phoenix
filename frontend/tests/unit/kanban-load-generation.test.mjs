// kanban-load-generation.test.mjs - a stale board read must not win.
//
// The defect (RT-8)
// ------------------
// `KanbanSection.load()` had no request generation. Three triggers overlap -
// the 12s poll, live board events and a workspace refresh - and each read is
// several awaits long, so the slower, older response landed last and overwrote
// newer cards with the board as it looked before the last move. The same
// function also cleared the error banner up front on every background refresh,
// erasing an unresolved failure before re-reading anything.
//
// No DOM is available here, so the shipped source is pinned structurally, the
// same way the other KanbanSection suites pin wiring a pure helper cannot
// prove. Each assertion names the failure it prevents.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const component = readFileSync(
  new URL("../../src/components/sections/KanbanSection.tsx", import.meta.url),
  "utf8",
);

const loadStart = component.indexOf("const load = async");
const loadEnd = component.indexOf("useEffect(", loadStart);
const body = component.slice(loadStart, loadEnd);

test("the load body was found", () => {
  assert.ok(loadStart > 0, "load() moved");
  assert.ok(loadEnd > loadStart, "the effect after load() moved");
});

test("every load takes a generation, and the newest one owns the board", () => {
  assert.match(component, /const loadGeneration = useRef\(0\);/);
  assert.match(
    body,
    /const generation = loadGeneration\.current \+ 1;\s*loadGeneration\.current = generation;/,
    "each load must bump the generation before its first await",
  );
  assert.match(
    body,
    /const isCurrent = \(\) => loadGeneration\.current === generation;/,
  );
});

test("a stale response cannot apply its cards, projects or errors", () => {
  assert.match(
    body,
    /const server = await listPluginKanbanCards\(activeScope\);\s*if \(!isCurrent\(\)\) return;/,
    "the server board read must check the generation before setCards",
  );
  assert.match(
    body,
    /hydrateKanbanCards\(\(reason\) => \{\s*if \(isCurrent\(\)\) \{/,
    "a discarded read's preference failure must not paint a banner",
  );
  assert.match(body, /\.then\(\(p\) => \{\s*if \(!isCurrent\(\)\) return;/);
  assert.match(body, /\.catch\(\(e\) => \{\s*if \(!isCurrent\(\)\) return;/);
  assert.match(
    body,
    /if \(isCurrent\(\)\) setCompanies\(c\);/,
    "the optional company list is discarded with its read",
  );
  assert.match(
    body,
    /catch \(e\) \{\s*if \(isCurrent\(\)\) setError\(errMsg\(e\)\);/,
  );
  assert.match(
    body,
    /finally \{\s*\/\/[\s\S]*?if \(isCurrent\(\)\) setLoading\(false\);/,
    "a superseded foreground read must not end the newest read's loading state",
  );
});

test("a background refresh does not erase an unresolved error", () => {
  assert.doesNotMatch(
    body,
    /if \(!opts\?\.refresh\) setLoading\(true\);\s*setError\(null\);/,
    "the old up-front clear ran on refresh too",
  );
  const gate = body.indexOf("if (!opts?.refresh) {");
  const clear = body.indexOf("setError(null)");
  assert.ok(gate > -1 && clear > gate, "the clear must sit inside the foreground-only block");
  assert.doesNotMatch(
    body.slice(gate, clear),
    /\}/,
    "setError(null) must be inside the `!opts.refresh` block, not after it",
  );
});

test("the retry control re-runs the load without handing it the click event", () => {
  // `onRetry` is wired to `onClick`, so a bare `onRetry={load}` passed the
  // MouseEvent as the board scope and retried against "[object Object]".
  assert.doesNotMatch(component, /onRetry=\{load\}/);
  assert.equal(
    (component.match(/onRetry=\{\(\) => void load\(\)\}/g) ?? []).length,
    3,
    "every retry call site keeps its event out of load()",
  );
});

test("load-owned banners clear only once their read has answered again", () => {
  const gate = body.indexOf("if (!opts?.refresh) {");
  const gateClose = body.indexOf(
    "}",
    body.indexOf("setServerBoardNotConfigured(null);", gate),
  );
  const foreground = body.slice(gate, gateClose);
  const count = (text, pattern) =>
    (text.match(new RegExp(pattern.replace(/[()]/g, "\\$&"), "g")) ?? []).length;
  // A foreground load is an explicit retry: it may clear the banners whose
  // reads it repeats. A background refresh never enters that block.
  assert.equal(count(foreground, "setError(null)"), 1);
  for (const [clear, owner] of [
    ["setServerBoardError(null)", "const server = await listPluginKanbanCards(activeScope);"],
    ["setServerBoardNotConfigured(null)", "const server = await listPluginKanbanCards(activeScope);"],
    ["setProjectsError(null)", "listProjects()"],
  ]) {
    assert.equal(count(foreground, clear), 1, `${clear} is a foreground retry clear`);
    assert.equal(count(body, clear), 2, `${clear} is also cleared by its own read`);
    assert.ok(
      body.lastIndexOf(clear) > body.indexOf(owner),
      `${clear} must follow the read that can resolve it`,
    );
  }
});
