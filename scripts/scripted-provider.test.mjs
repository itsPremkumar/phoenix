import assert from "node:assert/strict";
import test from "node:test";
import { FILE_PROOF, TOOL_REFUSED, TOOL_VERIFIED, WAITING_MARKER, modelRequestObservation, scriptedReply, writeScriptedResponse } from "./scripted-provider.mjs";

test("tool scenarios require a real write/result/read sequence before claiming verification", () => {
  const messages = [{ role: "user", content: "[fixture:tool] inspect the governed workflow" }];
  const write = scriptedReply({ messages });
  assert.equal(write.calls[0].function.name, "fs_write");
  assert.deepEqual(JSON.parse(write.calls[0].function.arguments), { path: "e2e-proof.txt", content: FILE_PROOF });
  messages.push({ role: "tool", tool_call_id: "fixture-write", content: "file written" });
  const read = scriptedReply({ messages });
  assert.equal(read.calls[0].function.name, "fs_read");
  messages.push({ role: "tool", tool_call_id: "fixture-read", content: FILE_PROOF });
  assert.equal(scriptedReply({ messages }).content, TOOL_VERIFIED);
  messages.at(-1).content = "read failed";
  assert.notEqual(scriptedReply({ messages }).content, TOOL_VERIFIED);
});

test("denied tools are not retried or reported as successful", () => {
  const reply = scriptedReply({ messages: [{ role: "user", content: "[fixture:deny] do the task" },
    { role: "tool", tool_call_id: "fixture-write", content: "approval denied by operator" }] });
  assert.equal(reply.content, TOOL_REFUSED);
  assert.equal(reply.calls, undefined);
});

test("earlier turns do not satisfy the current turn's tool requirements", () => {
  const reply = scriptedReply({ messages: [{ role: "tool", tool_call_id: "fixture-read", content: FILE_PROOF },
    { role: "user", content: "[fixture:tool] start another run" }] });
  assert.equal(reply.calls[0].id, "fixture-write");
});

test("cancellation and crash scenarios expose a bounded held stream", () => {
  for (const marker of ["[fixture:cancel]", "[fixture:crash]"]) {
    assert.deepEqual(scriptedReply({ messages: [{ role: "user", content: marker }] }), { content: WAITING_MARKER, hold: true });
  }
});

test("streamed tool calls and final usage follow the actual adapter protocol", () => {
  let output = "";
  const response = { writeHead() {}, write(value) { output += value; }, end(value = "") { output += value; } };
  const reply = scriptedReply({ messages: [{ role: "user", content: "[fixture:tool]" }] });
  writeScriptedResponse({ stream: true, model: "fixture-secondary" }, response, "fixture-id", reply);
  const frames = output.split("\n\n").filter((frame) => frame.startsWith("data: {")).map((frame) => JSON.parse(frame.slice(6)));
  assert.equal(frames[0].choices[0].delta.tool_calls[0].index, 0);
  assert.equal(frames[0].model, "fixture-secondary");
  assert.equal(frames[1].choices[0].finish_reason, "tool_calls");
  assert.deepEqual(frames[1].usage, { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 });
  assert.ok(output.endsWith("data: [DONE]\n\n"));
});

test("routing evidence is bounded and cannot retain prompts, outputs or credentials", () => {
  const observed = modelRequestObservation({ model: "fixture-secondary", api_key: "must-not-retain",
    messages: [{ role: "user", content: "private prompt" },
      ...Array.from({ length: 9 }, (_, index) => ({ role: "tool", tool_call_id: `call-${index}`, content: "private result" }))],
  }, 12);
  assert.deepEqual(observed, { sequence: 12, model: "fixture-secondary", tool_result_ids: ["call-5", "call-6", "call-7", "call-8"] });
  assert.doesNotMatch(JSON.stringify(observed), /must-not-retain|private prompt|private result|api_key/);
  assert.equal(modelRequestObservation({ model: "x".repeat(1000), messages: [{ role: "tool", tool_call_id: "c".repeat(1000) }] }, 1).model.length, 128);
  assert.equal(modelRequestObservation({ messages: [{ role: "tool", tool_call_id: "c".repeat(1000) }] }, 1).tool_result_ids[0].length, 256);
  assert.deepEqual(modelRequestObservation({}, 1), { sequence: 1, model: null, tool_result_ids: [] });
});
