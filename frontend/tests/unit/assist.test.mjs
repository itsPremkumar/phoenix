// assist.test.mjs — the composer's magic wand goes through `polishDraft`.
//
// The wand is only as real as this client call: it must POST the draft (and the
// thread, when there is one) to /input-polish and hand the server's rewrite
// back to the composer. A response without text must keep the operator's draft
// instead of clearing the input.
import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const { polishDraft } = await import(moduleUrl("assist", { stubs: { "./http": httpUrl } }));
const { setHttpHandler } = await import(httpUrl);

test("polishDraft posts the draft and thread and returns the rewrite", async () => {
  const calls = [];
  setHttpHandler((path, method, payload) => {
    calls.push({ path, method, payload });
    return { text: "Hello, this is you.", changed: true };
  });

  const result = await polishDraft("hellothis is you", "thread-1");

  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, "/input-polish");
  assert.equal(calls[0].method, "POST");
  assert.deepEqual(calls[0].payload, {
    text: "hellothis is you",
    thread_id: "thread-1",
  });
  assert.deepEqual(result, { text: "Hello, this is you.", changed: true });
});

test("polishDraft keeps the draft when the server sends no text", async () => {
  let sent;
  setHttpHandler((_path, _method, payload) => {
    sent = payload;
    return { changed: false };
  });

  const result = await polishDraft("keep me");

  // `thread_id` stays undefined here; JSON.stringify drops it on the wire.
  assert.deepEqual(sent, { text: "keep me", thread_id: undefined });
  assert.deepEqual(result, { text: "keep me", changed: false });
});

test("polishDraft reports a failed request instead of inventing a rewrite", async () => {
  setHttpHandler(() => {
    throw new Error("the gateway is unreachable");
  });

  await assert.rejects(() => polishDraft("keep me"), /the gateway is unreachable/);
});
