// W2: api.ts uses configuredFetchWithTimeout for its 30s/32s read policy.
//
// The constants are shortened in the *test copy* only so the two timeout
// windows are observable without a 32-second test. The wrapper still maps the
// configured timeout to ApiRequestTimeoutError with the exact sentence, and a
// failed thread-list read is still a tri-state verdict — never `[]`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const source = read("../../src/lib/api.ts")
  .replace("const PAGE_REQUEST_TIMEOUT_MS = 30_000;", "const PAGE_REQUEST_TIMEOUT_MS = 1_000;")
  .replace(
    "const THREAD_LIST_TIMEOUT_RETRY_MS = 2_000;",
    "const THREAD_LIST_TIMEOUT_RETRY_MS = 1_000;",
  );
const code = ts
  .transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  })
  .outputText.replace(
    /from "\.\/(api-client|api-envelope|sse-reducer|reasoning-effort)"/g,
    (_, dependency) => `from "${moduleUrl(dependency)}"`,
  );
const api = await import(`data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`);

function restore() {
  delete globalThis.__phoenixFetch__;
}

function json(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function hangOnAbort(_path, init) {
  return new Promise((_resolve, reject) => {
    init.signal.addEventListener("abort", () => reject(init.signal.reason ?? new Error("aborted")));
  });
}

test("the configured policy keeps 30s + 2s and the 32-second sentence", () => {
  const original = read("../../src/lib/api.ts");
  assert.match(original, /const PAGE_REQUEST_TIMEOUT_MS = 30_000;/);
  assert.match(original, /const THREAD_LIST_TIMEOUT_RETRY_MS = 2_000;/);
  assert.match(original, /configuredFetchWithTimeout\(\{/);
  assert.match(original, /retryTimeoutMs: THREAD_LIST_TIMEOUT_RETRY_MS/);
  assert.match(original, /PAGE_REQUEST_TIMEOUT_MS \+ THREAD_LIST_TIMEOUT_RETRY_MS/);
});

test("the per-request hook is installed after import and a good page succeeds", async () => {
  restore();
  const calls = [];
  globalThis.__phoenixFetch__ = async (path, init) => {
    calls.push({ path, init });
    return json({ data: [{ thread_id: "t-1", title: "first" }], has_more: false });
  };
  const result = await api.fetchThreadsResult();
  assert.equal(result.ok, true);
  assert.deepEqual(
    result.value.map((t) => t.thread_id),
    ["t-1"],
  );
  assert.equal(calls[0].path, "/threads/search");
  restore();
});

test("a failed list read is { ok: false }, never an empty success", async () => {
  restore();
  globalThis.__phoenixFetch__ = async () => {
    throw new Error("socket gone");
  };
  const result = await api.fetchThreadsResult();
  assert.equal(result.ok, false);
  assert.equal(result.error, "The request could not be completed. Check your connection.");
  assert.equal(Array.isArray(result.value), false);
  restore();
});

test("a network failure gets exactly one bounded retry", async () => {
  restore();
  let attempts = 0;
  globalThis.__phoenixFetch__ = async () => {
    attempts += 1;
    if (attempts === 1) throw new Error("socket gone");
    return json({ data: [{ id: "t-2" }], has_more: false });
  };
  const result = await api.fetchThreadsResult();
  assert.equal(result.ok, true);
  assert.equal(attempts, 2);
  restore();
});

test("the two timeout windows still report the combined ceiling verbatim", async () => {
  restore();
  globalThis.__phoenixFetch__ = hangOnAbort;
  const result = await api.fetchThreadsResult();
  assert.equal(result.ok, false);
  assert.equal(result.error, "Request timed out after 2 seconds.");
  restore();
});

test("a later page failure keeps the accepted pages as an incomplete success", async () => {
  restore();
  let call = 0;
  globalThis.__phoenixFetch__ = async () => {
    call += 1;
    if (call === 1) {
      return json({
        data: [
          { thread_id: "t-1", created_at: "2026-01-01T00:00:00Z" },
          { thread_id: "t-2", created_at: "2026-01-02T00:00:00Z" },
        ],
        has_more: true,
        next_before_seq: 42,
      });
    }
    throw new Error("socket gone on page 2");
  };
  const result = await api.fetchThreadsResult(3);
  assert.equal(result.ok, true);
  assert.deepEqual(
    result.value.map((t) => t.thread_id),
    ["t-1", "t-2"],
  );
  assert.equal(result.resumeCursor, 2, "the thread list resumes at the next offset");
  assert.match(result.incomplete, /Check your connection/);
  restore();
});
