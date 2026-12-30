// queued-send.test.mjs - the composer's send queue (D-14).
//
// Enter during a run used to be swallowed silently. The shell now keeps the
// message in a visible queue and dispatches exactly one item when a run
// settles. This file pins the state machine's two load-bearing properties -
// nothing is lost, nothing is dispatched twice - plus the wiring that makes
// the shell use it instead of dropping the keystroke.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const dataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;

const compiled = ts.transpileModule(
  readFileSync(
    new URL("../../src/components/chat/composer/queued-send.ts", import.meta.url),
    "utf8",
  ),
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } },
).outputText;

const q = await import(dataUrl(compiled));

const message = (id, text, threadId = "thread-a") => ({ id, text, threadId });

// ── enqueue ──────────────────────────────────────────────────────────────────

test("messages queue in FIFO order and are trimmed on the way in", () => {
  let state = q.emptyQueuedSends();
  state = q.enqueueQueuedSend(state, message("1", "  first  "));
  state = q.enqueueQueuedSend(state, message("2", "second"));
  assert.deepEqual(
    state.pending.map((item) => [item.id, item.text]),
    [
      ["1", "first"],
      ["2", "second"],
    ],
  );
});

test("a blank message is refused rather than queued as an empty chip", () => {
  const state = q.emptyQueuedSends();
  assert.equal(q.enqueueQueuedSend(state, message("1", "   ")), state);
});

test("the same id never enters the queue twice", () => {
  const state = q.enqueueQueuedSend(q.emptyQueuedSends(), message("1", "hello"));
  const again = q.enqueueQueuedSend(state, message("1", "hello again"));
  assert.equal(again, state, "a duplicate insert is a no-op, not a second chip");
  assert.equal(again.pending.length, 1);
});

test("identical text under different ids is two messages, not a duplicate", () => {
  // The id is the identity: an operator may legitimately send the same
  // sentence twice, and dropping the second would lose a message.
  let state = q.enqueueQueuedSend(q.emptyQueuedSends(), message("1", "same"));
  state = q.enqueueQueuedSend(state, message("2", "same"));
  assert.equal(state.pending.length, 2);
});

// ── cancel ──────────────────────────────────────────────────────────────────

test("cancel removes exactly the named message", () => {
  let state = q.emptyQueuedSends();
  state = q.enqueueQueuedSend(state, message("1", "first"));
  state = q.enqueueQueuedSend(state, message("2", "second"));
  state = q.enqueueQueuedSend(state, message("3", "third"));
  const after = q.cancelQueuedSend(state, "2");
  assert.deepEqual(
    after.pending.map((item) => item.id),
    ["1", "3"],
  );
  assert.equal(q.cancelQueuedSend(after, "missing"), after, "an unknown id is a no-op");
});

// ── dispatch on settle ──────────────────────────────────────────────────────

test("one settle dispatches exactly one message, and removes it", () => {
  let state = q.emptyQueuedSends();
  state = q.enqueueQueuedSend(state, message("1", "first"));
  state = q.enqueueQueuedSend(state, message("2", "second"));

  const first = q.takeNextQueuedSend(state, "thread-a");
  assert.equal(first.next?.id, "1");
  assert.deepEqual(
    first.state.pending.map((item) => item.id),
    ["2"],
  );

  // Advancing with the returned state can never yield #1 again: taking is
  // also removing, so a second settle cannot dispatch a duplicate.
  const second = q.takeNextQueuedSend(first.state, "thread-a");
  assert.equal(second.next?.id, "2");
  assert.equal(q.takeNextQueuedSend(second.state, "thread-a").next, null);
});

test("a message queued in another chat waits for its own chat", () => {
  let state = q.enqueueQueuedSend(q.emptyQueuedSends(), message("1", "for A", "thread-a"));
  state = q.enqueueQueuedSend(state, message("2", "for B", "thread-b"));
  const onB = q.takeNextQueuedSend(state, "thread-b");
  assert.equal(onB.next?.id, "2", "the FIFO head for B, not the global head");
  assert.deepEqual(
    onB.state.pending.map((item) => item.id),
    ["1"],
  );
});

test("a message queued before a chat exists follows the settling chat", () => {
  const state = q.enqueueQueuedSend(q.emptyQueuedSends(), message("1", "new chat", null));
  assert.equal(q.takeNextQueuedSend(state, "thread-a").next?.id, "1");
});

test("nothing is dispatched when the queue is empty", () => {
  const state = q.emptyQueuedSends();
  const result = q.takeNextQueuedSend(state, "thread-a");
  assert.equal(result.next, null);
  assert.equal(result.state, state);
});

// ── the wiring claims ──────────────────────────────────────────────────────

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("ChatView queues a busy submit instead of dropping it", () => {
  const chatView = read("../../src/components/ChatView.tsx");
  assert.match(chatView, /from "@\/components\/chat\/composer\/queued-send"/);
  assert.match(chatView, /enqueueQueuedSend\(/);
  // The busy branch must precede the plain send and clear the draft only
  // after the message is safely in the queue.
  const busy = chatView.match(
    /if \(isLoading \|\| activeRunRef\.current\) \{\s*queueCurrentMessage\(input\);\s*setInput\(""\);\s*return;/,
  );
  assert.ok(busy, "handleSubmit keeps a busy message in the queue and clears the draft");
});

test("ChatView dispatches on settle through the take helper", () => {
  const chatView = read("../../src/components/ChatView.tsx");
  assert.match(chatView, /takeNextQueuedSend\(queuedSendsRef\.current, activeThreadId\)/);
  // Dispatch is driven by the run lifecycle, so it must re-evaluate when the
  // run settles and stay out while one is in flight.
  assert.match(chatView, /if \(isLoading \|\| activeRunRef\.current\) return;/);
  assert.match(chatView, /\[isLoading, activeThreadId, queuedSends\]/);
  // The dispatch must not destroy a draft the operator typed while waiting:
  // sendMessage clears the composer for the message it sends, and this draft
  // is not that message.
  assert.match(
    chatView,
    /const draft = draftValueRef\.current;[\s\S]*sendMessageRef\.current\(next\.text\);[\s\S]*if \(draft\) setInput\(draft\);/,
  );
});

test("the composer's Enter key reaches the host while a run is active", () => {
  const composer = read("../../src/components/Composer.tsx");
  const enter = composer.match(/if \(e\.key === "Enter" && !e\.shiftKey\) \{[\s\S]*?\n {4}\}/);
  assert.ok(enter, "the Enter branch exists");
  assert.doesNotMatch(
    enter[0],
    /!isLoading/,
    "Enter must not be discarded while a run is active - the host queues it",
  );
  assert.match(enter[0], /if \(input\.trim\(\)\) onSubmit\(\);/);
});

test("the composer renders queued messages with a cancel action", () => {
  const composer = read("../../src/components/Composer.tsx");
  assert.match(composer, /aria-label="Queued messages"/);
  assert.match(composer, /Cancel queued message/);
  assert.match(composer, /onCancelQueuedSend\(queued\.id\)/);
  assert.match(composer, /press Enter to queue your message/);
});
