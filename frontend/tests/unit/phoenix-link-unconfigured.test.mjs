// phoenix-link-unconfigured.test.mjs — an off Phoenix Link is quiet; a broken
// one is not.
//
// Phoenix Link is config-gated. On an installation without it, the backend
// answers 503 with an empty body, and the External Phoenix panel used to fire
// identity + contacts + messages twice each (StrictMode replays the mount
// effect) and render the 503s as errors. The rules pinned here:
//
//   * an empty 503 is "not configured" — stated once, in the inbox note;
//   * a 503 the server explained, a 500, or any other failure is still an
//     error, never folded into the quiet state;
//   * concurrent reads of one endpoint share one request, and a later read is
//     a fresh read (the dedupe is in-flight only, never a stale cache).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

class ApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

const asList = (body, keys) => {
  if (Array.isArray(body)) return body;
  for (const key of keys) {
    if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
  }
  return [];
};

/** Load the real client with a stubbed transport; returns the module + GET log. */
function load(getImpl) {
  const calls = [];
  const source = ts.transpileModule(read("../../src/lib/phoenix-link.ts"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const http = {
    ApiError,
    get: (path) => {
      calls.push(path);
      return getImpl(path);
    },
    send: async () => {
      throw new Error("send must not be used by a read");
    },
    asList,
  };
  const exports = {};
  new Function("exports", "module", "require", source)(
    exports,
    { exports },
    (id) => {
      if (id === "./http") return http;
      if (id === "./api-client") {
        return {
          apiFetch: async () => {
            throw new Error("apiFetch must not be used by a read");
          },
        };
      }
      if (id === "./api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`unexpected require ${id}`);
    },
  );
  return { mod: exports, calls };
}

const empty503 = () => new ApiError(503, "Request failed (HTTP 503).");

test("an unconfigured link is one quiet probe, not four failed reads", async () => {
  const { mod, calls } = load(async () => {
    throw empty503();
  });
  // The panel mounts identity, contacts and messages together.
  const [identity, contacts, inbox] = await Promise.all([
    mod.getPhoenixLinkIdentity(),
    mod.getPhoenixLinkContacts(),
    mod.listPhoenixLinkMessages(),
  ]);
  assert.equal(identity, null);
  // Contacts stay silent: the inbox owns the one "not configured" sentence.
  assert.deepEqual(contacts, { contacts: [], available: false });
  assert.equal(inbox.available, false);
  assert.equal(inbox.note, mod.PHOENIX_LINK_NOT_CONFIGURED);
  // Only the identity probe hit the network; the other two read its verdict.
  assert.deepEqual(calls, ["/phoenix-link/identity"]);
  // An off feature is not a failure.
  assert.equal(mod.getPhoenixLinkIdentityFailure(), null);
});

test("an unconfigured verdict is not re-probed on the next mount", async () => {
  const { mod, calls } = load(async () => {
    throw empty503();
  });
  await mod.listPhoenixLinkMessages();
  await mod.listPhoenixLinkMessages();
  assert.equal(calls.length, 1, "a known-off link must not probe again");
});

test("a 503 with an error body stays an error", async () => {
  const detail = "Phoenix Link is disabled; set [phoenix_link] enabled = true";
  const { mod } = load(async () => {
    throw new ApiError(503, `Request failed (HTTP 503). ${detail}`);
  });
  const inbox = await mod.listPhoenixLinkMessages();
  assert.equal(inbox.available, false);
  assert.notEqual(inbox.note, mod.PHOENIX_LINK_NOT_CONFIGURED);
  assert.match(inbox.note, /disabled/);
  assert.match(mod.getPhoenixLinkIdentityFailure() ?? "", /disabled/);
});

test("a 500 is never downgraded to the quiet state", async () => {
  const { mod } = load(async () => {
    throw new ApiError(500, "Request failed (HTTP 500). the ledger is locked");
  });
  const inbox = await mod.listPhoenixLinkMessages();
  assert.equal(inbox.available, false);
  assert.notEqual(inbox.note, mod.PHOENIX_LINK_NOT_CONFIGURED);
  assert.match(inbox.note, /ledger is locked/);
  const contacts = await mod.getPhoenixLinkContacts();
  assert.equal(contacts.available, false);
  assert.match(contacts.note ?? "", /ledger is locked/);
});

test("a configured link reads normally and reports its inbox", async () => {
  const { mod, calls } = load(async (path) => {
    if (path === "/phoenix-link/identity") return { handle: "alice", enabled: true, relays: ["wss://r"] };
    if (path.startsWith("/phoenix-link/messages")) {
      return { messages: [{ id: "m1", from: "bob", text: "hi", at: 1, read: false }] };
    }
    if (path.startsWith("/phoenix-link/contacts")) return { contacts: [{ key: "bob", messages: 1 }] };
    throw new Error(`unexpected GET ${path}`);
  });
  const [identity, contacts, inbox] = await Promise.all([
    mod.getPhoenixLinkIdentity(),
    mod.getPhoenixLinkContacts(),
    mod.listPhoenixLinkMessages(),
  ]);
  assert.equal(identity?.handle, "alice");
  assert.equal(contacts.available, true);
  assert.equal(inbox.available, true);
  assert.equal(inbox.messages.length, 1);
  assert.equal(calls.filter((path) => path === "/phoenix-link/identity").length, 1);
});

test("concurrent mounts share one request; a later read fetches again", async () => {
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  let requests = 0;
  const { mod } = load(async () => {
    requests += 1;
    await gate;
    return { handle: "alice" };
  });
  const first = mod.getPhoenixLinkIdentity();
  const second = mod.getPhoenixLinkIdentity();
  assert.equal(requests, 1, "two mounts of the same read must share one request");
  release();
  const [a, b] = await Promise.all([first, second]);
  assert.equal(a?.handle, "alice");
  assert.equal(b?.handle, "alice");
  await mod.getPhoenixLinkIdentity();
  assert.equal(requests, 2, "the dedupe is in-flight only, never a stale cache");
});

test("the page renders a real identity failure through the shared store", () => {
  const section = read("../../src/components/sections/ExternalAlphaSection.tsx");
  assert.match(section, /subscribePhoenixLinkIdentityFailure/);
  assert.match(section, /Phoenix Link identity: \$\{linkIdentityFailure\}/);
});

test("a recovered identity read clears the published failure", async () => {
  let failing = true;
  const { mod } = load(async () => {
    if (failing) throw new ApiError(500, "Request failed (HTTP 500). boom");
    return { handle: "alice" };
  });
  await mod.getPhoenixLinkIdentity();
  assert.match(mod.getPhoenixLinkIdentityFailure() ?? "", /boom/);
  failing = false;
  await mod.getPhoenixLinkIdentity();
  assert.equal(mod.getPhoenixLinkIdentityFailure(), null);
});
