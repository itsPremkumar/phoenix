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
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const compiled = new Map(
  ["inbox", "comm", "group-activity", "api-envelope", "stable-hash"].map((name) => [
    name,
    ts.transpileModule(
      readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"),
      {
        compilerOptions: {
          target: ts.ScriptTarget.ES2022,
          module: ts.ModuleKind.CommonJS,
        },
      },
    ).outputText,
  ]),
);

const stableHash = {};
new Function("exports", "require", compiled.get("stable-hash"))(stableHash, (dependency) => {
  throw new Error(`Unexpected stable-hash dependency: ${dependency}`);
});

class FakeApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/** Shared `./http` stub: `get` is the mailbox read under test. */
function httpStub(get) {
  return {
    __esModule: true,
    ApiError: FakeApiError,
    errMsg: (e) => (e?.message) || "failed",
    get,
    send: async () => ({}),
    asList: (body, keys) => {
      if (Array.isArray(body)) return body;
      for (const k of keys) {
        if (body && typeof body === "object" && Array.isArray(body[k])) {
          return body[k];
        }
      }
      return [];
    },
    pick: (obj, keys, fallback) => {
      if (obj && typeof obj === "object") {
        for (const k of keys) {
          if (obj[k] !== undefined && obj[k] !== null) return obj[k];
        }
      }
      return fallback;
    },
  };
}

/** `inbox` over a stubbed `./http`. */
function inboxClient(get) {
  const exports = {};
  new Function("exports", "require", "process", "console", compiled.get("inbox"))(
    exports,
    (dependency) => {
      if (dependency === "./http") return httpStub(get);
      if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
    { env: {} },
    { error: () => {} },
  );
  return exports;
}

/**
 * `comm` over a stubbed `./inbox`. `mailbox(agent)` is what that agent's
 * mailbox read answers: rows, or a thrown error for an inaccessible inbox.
 */
function commClient({ roster, mailbox }) {
  const exports = {};
  const envelope = {};
  new Function("exports", "require", compiled.get("api-envelope"))(envelope, () => {
    throw new Error("api-envelope has no dependencies");
  });
  const groupActivity = {};
  new Function("exports", "require", compiled.get("group-activity"))(
    groupActivity,
    (dependency) => {
      if (dependency === "./api-envelope") return envelope;
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
  );
  const inbox = {
    __esModule: true,
    fetchRoster: async () => roster,
    fetchInbox: async (_threadId, agent) => mailbox(agent),
    registerRosterAgent: async () => {},
  };
  new Function("exports", "require", "process", "console", compiled.get("comm"))(
    exports,
    (dependency) => {
      if (dependency === "./inbox") return inbox;
      if (dependency === "./group-activity") return groupActivity;
      if (dependency === "./http") return httpStub(async () => ({}));
      if (dependency === "./group-rooms") return { listGroupRooms: async () => [] };
      if (dependency === "./preferences") {
        return { listReadCursors: async () => ({}), saveReadCursor: async () => {} };
      }
      if (dependency === "./sse-channel") {
        return { subscribeSseChannel: () => () => {} };
      }
      if (dependency === "./api-envelope") return envelope;
      if (dependency === "./stable-hash") return stableHash;
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
    { env: {} },
    { error: () => {} },
  );
  return exports;
}

test("a failed mailbox read rejects instead of claiming an empty inbox", async () => {
  const inbox = inboxClient(async () => {
    throw new FakeApiError(503, "gateway down");
  });
  await assert.rejects(inbox.fetchInbox("t1", "operator"), /gateway down/);
});

test("a genuinely empty mailbox still resolves to []", async () => {
  const inbox = inboxClient(async () => ({ messages: [] }));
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
  assert.deepEqual(threads.map((t) => t.peer), ["architect"]);
  assert.deepEqual(
    threads[0].messages.map((m) => m.content),
    ["take the flaky suite", "suite is green"],
  );
});
