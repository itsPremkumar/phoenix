import test from "node:test";
import assert from "node:assert/strict";
import { ApiError, SseParser, RunProjection, observeRun } from "./public/assets/browser-client.mjs";

test("SSE handles split CRLF, comments, multiline data and incomplete EOF", () => {
  const frames = [];
  const parser = new SseParser((frame) => frames.push(frame));
  parser.push(": keepalive\r");
  parser.push("\nid: 7\r\nevent: run-event\r\ndata: {\r\ndata: \"value\": 1}\r");
  parser.push("\n\r");
  parser.push("\ndata: incomplete", true);
  assert.deepEqual(frames, [{ id: "7", event: "run-event", data: "{\n\"value\": 1}" }]);
});

test("projection ignores duplicate events and renders tools and invalidated diffs", () => {
  const p = new RunProjection("run-test");
  const row = (seq, payload) => ({ seq, run_id: "run-test", kind: "chat.stream", payload });
  p.apply(row(1, { type: "started" }));
  p.apply(row(2, { type: "text_delta", text: "hello" }));
  p.apply(row(2, { type: "text_delta", text: "hello" }));
  p.apply(row(3, { type: "tool_call_started", call_id: "call", tool: "fs_read" }));
  p.apply(row(4, { type: "tool_call_completed", call_id: "call", status: "completed", output: "ok" }));
  p.apply(row(5, { type: "turn_diff", unified_diff: "" }));
  assert.equal(p.text, "hello");
  assert.equal(p.tools.get("call").output, "ok");
  assert.equal(p.diff, "");
  assert.equal(p.apply({ ...row(6, {}), run_id: "other" }), false);
});

const frame = (seq, text) => `id: ${seq}\nevent: run-event\ndata: ${JSON.stringify({ seq, run_id: "run-test", kind: "chat.stream", payload: { type: "text_delta", text } })}\n\n`;

test("disconnect reconnects with last event ID without restarting or duplicating work", async () => {
  const requests = [];
  const projection = new RunProjection("run-test");
  const outcome = await observeRun({
    runId: "run-test", wait: async () => {},
    fetchImpl: async (url, options) => {
      requests.push({ url, ...options });
      if (requests.length === 1) return new Response(frame(1, "one "));
      return new Response(frame(1, "one ") + frame(2, "two") + 'event: run-state\ndata: {"id":"run-test","state":"completed"}\n\n');
    },
    onEvent: (event) => projection.apply(event),
  });
  assert.equal(projection.text, "one two");
  assert.equal(outcome.cursor, 2);
  assert.equal(requests[1].headers["Last-Event-ID"], "1");
  assert(requests.every((request) => request.method === "GET"));
});

test("UTF-8 split across byte chunks is preserved", async () => {
  const bytes = new TextEncoder().encode(frame(1, "नमस्ते 😀") + 'event: run-state\ndata: {"id":"run-test","state":"completed"}\n\n');
  const stream = new ReadableStream({ start(controller) { for (const byte of bytes) controller.enqueue(Uint8Array.of(byte)); controller.close(); } });
  let text = "";
  await observeRun({ runId: "run-test", fetchImpl: async () => new Response(stream), onEvent: (row) => { text += row.payload.text; } });
  assert.equal(text, "नमस्ते 😀");
});

test("permission errors are not retried and retain actionable diagnostics", async () => {
  let calls = 0;
  await assert.rejects(observeRun({ runId: "run-test", fetchImpl: async () => {
    calls++;
    return new Response(JSON.stringify({ diagnostic: { message: "not permitted", code: "permission_denied" } }), { status: 403 });
  } }), (error) => error instanceof ApiError && error.diagnostic.code === "permission_denied");
  assert.equal(calls, 1);
});

test("reconnect attempts are bounded and abort prevents a new connection", async () => {
  let calls = 0;
  await assert.rejects(observeRun({ runId: "run-test", retries: 2, wait: async () => {}, fetchImpl: async () => { calls++; throw new Error("offline"); } }), /offline/);
  assert.equal(calls, 3);
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(observeRun({ runId: "run-test", signal: controller.signal, fetchImpl: async () => { throw new Error("must not fetch"); } }), { name: "AbortError" });
});
