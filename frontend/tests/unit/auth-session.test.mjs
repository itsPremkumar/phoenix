import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl } from "../support/test-modules.mjs";

function compiled(name, rewrite = (source) => source) {
  const source = rewrite(readFileSync(new URL(name, import.meta.url), "utf8"));
  const code = ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
  }).outputText;
  return `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
}
const apiUrl = compiled("../../src/lib/api-client.ts");
const auth = await import(
  compiled("../../src/lib/auth-session.ts", (source) =>
    source.replace('"./api-client"', JSON.stringify(apiUrl)),
  )
);
const history = await import(
  compiled("../../src/lib/history-store.ts", (source) =>
    source.replace('from "@/lib/generated/protocol"', `from "${moduleUrl("generated/protocol")}"`),
  )
);
const measured = {
  authenticated: true,
  id: "usr_owner",
  kind: "session",
  email: "owner@fixture.test",
  display_name: null,
  roles: ["owner"],
};

function runtime(t, handler) {
  const original = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ path: String(url), init });
    return handler(String(url), init, calls.length);
  };
  t.after(() => {
    globalThis.fetch = original;
  });
  return calls;
}

test("only measured authenticated identity is accepted", () => {
  assert.deepEqual(auth.parseBrowserSession(measured), {
    id: "usr_owner",
    kind: "session",
    email: "owner@fixture.test",
    display_name: null,
    roles: ["owner"],
  });
});

test("unmeasured identities cannot mount the private workspace", () => {
  for (const value of [
    null,
    {},
    { ...measured, authenticated: false },
    { ...measured, id: "../../src/other" },
    { ...measured, roles: [42] },
  ]) {
    assert.throws(() => auth.parseBrowserSession(value), /identity/);
  }
});

test("an unauthorized browser reads setup status rather than pretending the backend is offline", async (t) => {
  const calls = runtime(t, (path) =>
    path.endsWith("/me")
      ? Response.json({ detail: "authentication required" }, { status: 401 })
      : Response.json({ needs_setup: true }),
  );
  assert.deepEqual(await auth.fetchBrowserSession(), { status: "sign_in", needsSetup: true });
  assert.deepEqual(
    calls.map((call) => call.path),
    ["/api/v1/auth/me", "/api/v1/auth/setup-status"],
  );
});

test("a datastore outage is not a successful account-setup discovery", async (t) => {
  const calls = runtime(t, () =>
    Response.json({ detail: "Datastore unavailable" }, { status: 503 }),
  );
  await assert.rejects(auth.fetchBrowserSession(), /Datastore unavailable/);
  assert.equal(calls.length, 1);
});

test("first-account sign-in verifies the retained cookie with an authoritative read", async (t) => {
  const calls = runtime(t, (path) =>
    path.endsWith("/me")
      ? Response.json(measured)
      : Response.json({ created: true, kind: "session" }),
  );
  const session = await auth.signInBrowser(" owner@fixture.test ", "fixture-only-password", true);
  assert.equal(session.id, "usr_owner");
  assert.deepEqual(
    calls.map((call) => call.path),
    ["/api/v1/auth/initialize", "/api/v1/auth/login/local", "/api/v1/auth/me"],
  );
  assert.equal(JSON.parse(calls[0].init.body).email, "owner@fixture.test");
  assert.ok(calls.every((call) => call.init.credentials === "include"));
  assert.ok(calls.every((call) => !call.init.headers.has("authorization")));
});

test("an HTTP 200 login body is not evidence that a usable session exists", async (t) => {
  runtime(t, (path) =>
    path.endsWith("/me")
      ? Response.json({ detail: "cookie not accepted" }, { status: 401 })
      : path.endsWith("setup-status")
        ? Response.json({ needs_setup: false })
        : Response.json({ kind: "session" }),
  );
  await assert.rejects(
    auth.signInBrowser("owner@fixture.test", "password"),
    /session was not accepted/,
  );
});

test("sign-out is confirmed only when the subsequent private read is rejected", async (t) => {
  const calls = runtime(t, (path) =>
    path.endsWith("/me")
      ? Response.json({ detail: "authentication required" }, { status: 401 })
      : Response.json({ revoked: true }),
  );
  await auth.signOutBrowser();
  assert.deepEqual(
    calls.map((call) => call.path),
    ["/api/v1/auth/logout", "/api/v1/auth/me"],
  );
});

test("a failed revocation never claims that the user was signed out", async (t) => {
  runtime(t, (path) =>
    path.endsWith("/me") ? Response.json(measured) : Response.json({ revoked: false }),
  );
  await assert.rejects(auth.signOutBrowser(), /sign-out was not confirmed/);
});

test("human-account history keys do not collide with one another or the preserved legacy archive", () => {
  assert.equal(history.historyDatabaseName(null), "alpha-chat-history");
  assert.notEqual(history.historyDatabaseName("usr_one"), history.historyDatabaseName("usr_two"));
  assert.notEqual(history.historyDatabaseName("usr_one"), history.historyDatabaseName(null));
  assert.throws(() => history.historyDatabaseName("../../src/other"), /Invalid/);
  const source = readFileSync(new URL("../../src/lib/history-store.ts", import.meta.url), "utf8");
  // Owner scoping now goes through an owner key that selects both the
  // projection and its own IndexedDB database.
  assert.match(source, /ownerKey\(owner\)/);
  assert.match(source, /ownerStates\.get\(key\)/);
  assert.match(source, /historyDatabaseName\(owner\)/);
});
