import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

function read(path) {
  return readFileSync(new URL(path, import.meta.url), "utf8");
}

test("ChatView mounts the batch board only for the selected persisted thread", () => {
  const chat = read("../../src/components/ChatView.tsx");
  // Lazy surface: the declaration must still resolve the named export.
  assert.match(
    chat,
    /const ThreadBatchRunBoard = dynamic\(\s*\(\)\s*=>\s*import\("@\/components\/ThreadBatchRunBoard"\)\s*\.then\(\(m\) => \(\{\s*default:\s*m\.ThreadBatchRunBoard\s*\}\)\)/,
  );
  assert.match(chat, /<ThreadBatchRunBoard\s+threadId=\{networkWaitThreadId\}/);
  const component = read("../../src/components/ThreadBatchRunBoard.tsx");
  assert.ok(component.includes("listBatches(threadId)"));
  assert.ok(component.includes("batchItems(threadId, batchId)"));
  assert.ok(
    component.includes("threadIdRef.current !== threadId"),
    "stale thread replies cannot replace current rows",
  );
  assert.ok(
    component.includes("{item.resultPreview}"),
    "task output is visible in chat batch details",
  );
  assert.ok(
    component.includes("{item.error}"),
    "task failure detail is visible in chat batch details",
  );
});

test("batch progress polls only while work is active or the last read failed", () => {
  const component = read("../../src/components/ThreadBatchRunBoard.tsx");
  assert.ok(component.includes('new Set(["queued", "running", "cancelling"])'));
  assert.match(component, /hasActiveRef\.current \|\| hasErrorRef\.current/);
  assert.ok(component.includes("}, 3_000)"));
});

test("a failed refresh preserves rows and is visibly distinguished from an empty list", () => {
  const component = read("../../src/components/ThreadBatchRunBoard.tsx");
  assert.ok(component.includes("setError(cause instanceof Error ? cause.message : String(cause))"));
  assert.ok(component.includes("shown rows are the last read state"));
  assert.ok(component.includes("loaded && batches.length === 0 && !error"));
});

test("the batch cap is disclosed with the real total instead of silently slicing", () => {
  const component = read("../../src/components/ThreadBatchRunBoard.tsx");
  assert.ok(component.includes("const MAX_BOARD_BATCHES = 3;"));
  assert.ok(component.includes("setBatches(result.slice(0, MAX_BOARD_BATCHES))"));
  assert.ok(component.includes("setBatchTotal(result.length)"));
  assert.match(component, /Showing \{batches\.length\} of \{batchTotal\} batches/);
  assert.match(component, /the rest are in Team Ops/);
});
