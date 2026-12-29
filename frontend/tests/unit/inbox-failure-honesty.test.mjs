// A failed mailbox read is not an empty mailbox.
//
// `fetchInbox` used to catch every error into `[]`, so a Gateway failure was
// indistinguishable from "this agent has no messages": the Direct list
// rendered "No direct threads" and the agent inbox panel rendered an empty
// list. The roster read in the same module already propagates; this pins that
// the mailbox read does too, while a genuinely empty answer still maps to [].
//
// `listDmThreads` sits above it: it tolerates ONE inaccessible agent mailbox
// on purpose, but when every mailbox read failed there is no measurement
// behind an empty Direct list, so it must reject and let the workspace render
// its "A2A threads unavailable" state.

import assert from "node:assert/strict";
import test from "node:test";
import { createMessageClientTestContext, FakeApiError } from "./message-client-test-support.mjs";

const { createInboxClient, createCommClient } = createMessageClientTestContext(import.meta.url);
const commClient = (options) => createCommClient(options).comm;

test("a failed mailbox read rejects instead of claiming an empty inbox", async () => {
  const { inbox } = createInboxClient(async () => {
    throw new FakeApiError(503, "gateway down");
  });
  await assert.rejects(inbox.fetchInbox("t1", "operator"), /gateway down/);
});

test("a genuinely empty mailbox still resolves to []", async () => {
  const { inbox } = createInboxClient(async () => ({ messages: [] }));
  assert.deepEqual(await inbox.fetchInbox("t1", "operator"), []);
});

/* ---------------- The projection: listDmThreads failure states ---------------- */

const row = (id, from, to, content) => ({
  id,
  from,
  to,
  content,
  kind: "message",
  read: true,
  createdAt: null,
});

test("when every mailbox read fails, listDmThreads rejects instead of claiming no threads", async () => {
  const comm = commClient({
    roster: [{ name: "architect" }, { name: "coder" }],
    mailbox: () => {
      throw new Error("mailbox unavailable");
    },
  });
  await assert.rejects(comm.listDmThreads("t1"), /mailbox/);
});

test("one inaccessible mailbox still lists every other direct thread", async () => {
  const comm = commClient({
    roster: [{ name: "architect" }, { name: "coder" }],
    mailbox: (agent) => {
      if (agent === "coder") throw new Error("mailbox unavailable");
      return [
        row("m1", "operator", "architect", "take the flaky suite"),
        row("m2", "architect", "operator", "suite is green"),
      ];
    },
  });
  const threads = await comm.listDmThreads("t1");
  assert.deepEqual(
    threads.map((t) => t.peer),
    ["architect"],
  );
  assert.deepEqual(
    threads[0].messages.map((m) => m.content),
    ["take the flaky suite", "suite is green"],
  );
});
