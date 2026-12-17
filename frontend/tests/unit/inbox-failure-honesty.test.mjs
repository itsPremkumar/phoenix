// A failed mailbox read is not an empty mailbox.
//
// `fetchInbox` used to catch every error into `[]`, so a Gateway failure was
// indistinguishable from "this agent has no messages": the Direct list
// rendered "No direct threads" and the agent inbox panel rendered an empty
// list. The roster read in the same module already propagates; this pins that
// the mailbox read does too, while a genuinely empty answer still maps to [].

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const compiled = ts.transpileModule(
  readFileSync(new URL("../../src/lib/inbox.ts", import.meta.url), "utf8"),
  {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.CommonJS,
    },
  },
).outputText;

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
    errMsg: (e) => (e && e.message) || "failed",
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
  new Function("exports", "require", "process", "console", compiled)(
    exports,
    (dependency) => {
      if (dependency === "./http") return httpStub(get);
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
