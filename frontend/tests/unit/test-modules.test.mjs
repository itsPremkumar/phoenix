// Unit coverage for the shared test loader's stub injection.
//
// `moduleUrl()` keeps its original one-argument behaviour for the migrated
// suites; the options form exists for the loaders that need to replace one
// import of the module under test (most often `./http`) with a stub. These
// tests pin that contract directly so a broken rewrite fails here rather than
// as wrong behaviour inside one migrated suite.
import assert from "node:assert/strict";
import test from "node:test";
import {
  controllableHttpStubUrl,
  controllableStub,
  moduleUrl,
  stubUrl,
} from "../support/test-modules.mjs";

test("stubUrl wraps stub source text as a resolvable data URL", async () => {
  const mod = await import(stubUrl(`
    export const answer = 42;
    export function double(value) { return value * 2; }
  `));
  assert.equal(mod.answer, 42);
  assert.equal(mod.double(21), 42);
});

test("the controllable http stub exposes the http surface the clients import", async () => {
  const url = controllableHttpStubUrl();
  assert.equal(controllableStub(), url, "the alias must resolve to the same shared stub instance");

  const stub = await import(url);
  assert.equal(stub.DEFAULT_TIMEOUT_MS, 60000);
  assert.equal(stub.GATEWAY_BASE, "/api");
  assert.equal(stub.pick({ a: null, b: 2 }, ["a", "b"], 9), 2);
  assert.equal(stub.pick({ a: null }, ["a"], 9), 9);
  assert.deepEqual(stub.asList([{ id: 1 }], ["items"]), [{ id: 1 }]);
  assert.deepEqual(stub.asList({ items: [{ id: 2 }] }, ["items"]), [{ id: 2 }]);
  assert.deepEqual(stub.asList({ items: "nope" }, ["items"]), []);
  assert.equal(stub.errMsg(new Error("down")), "down");
  assert.equal(stub.errMsg("down"), "Something went wrong.");

  const apiError = new stub.ApiError(503, "gateway down");
  assert.ok(apiError instanceof Error);
  assert.equal(apiError.status, 503);
  assert.equal(apiError.message, "gateway down");

  stub.setHttpHandler((path, method, payload, timeoutMs) => ({ path, method, payload, timeoutMs }));
  assert.deepEqual(await stub.get("/reads", 123), { path: "/reads", method: "GET", payload: undefined, timeoutMs: 123 });
  assert.deepEqual(
    await stub.send("/writes", "POST", { ok: true }, 456),
    { path: "/writes", method: "POST", payload: { ok: true }, timeoutMs: 456 },
  );

  // The `setHandler` spelling used by the arena/subagent loaders drives the
  // same handler as `setHttpHandler`.
  stub.setHandler((path, method) => `${method} ${path}`);
  assert.equal(await stub.get("/aliased"), "GET /aliased");
});

test("moduleUrl injects a data-URL stub for the exact import specifier", async () => {
  const httpUrl = controllableHttpStubUrl();
  const goals = await import(moduleUrl("goals", { stubs: { "./http": httpUrl } }));
  const { setHttpHandler } = await import(httpUrl);

  setHttpHandler((path, method) => {
    assert.equal(path, "/goals/contracts");
    assert.equal(method, "GET");
    return [
      { id: "gc_1", owner_id: "u1", created_at: 1760000000.25, updated_at: 1760000010, objective: "Ship digest", status: "active" },
    ];
  });

  assert.deepEqual(await goals.listGoalContracts(), [
    { id: "gc_1", owner_id: "u1", created_at: 1760000000.25, updated_at: 1760000010, objective: "Ship digest", status: "active" },
  ]);
});

test("moduleUrl wraps stub source text supplied inline", async () => {
  const network = await import(moduleUrl("network", {
    stubs: {
      "./http": `
        export async function get(path) {
          if (path !== "/ops/network") throw new Error("unexpected path: " + path);
          return { reported: true, reason: "", state: "online", state_detail: "", allows_network_attempt: true, latency_ms: 7, monitoring: true, observed_age_seconds: 1, targets: [], retry: {}, parked_durability: "installed", parked_sessions: null, last_observation: null, notes: [] };
        }
        export async function send(path, method) { throw new Error("unexpected send: " + method + " " + path); }
      `,
    },
  }));

  const status = await network.fetchConnectivity();
  assert.equal(status.state, "online");
  assert.equal(status.latency_ms, 7);
});

test("a stubbed load does not poison the plain module cache", async () => {
  const plainUrl = moduleUrl("network");
  const stubbedUrl = moduleUrl("network", { stubs: { "./http": controllableHttpStubUrl() } });
  assert.match(plainUrl, /^data:text\/javascript;base64,/);
  assert.notEqual(stubbedUrl, plainUrl);
  assert.equal(moduleUrl("network"), plainUrl, "the one-argument form must keep returning the plain module");
});

test("a stub whose specifier the module never imports fails loudly", async () => {
  assert.throws(
    () => moduleUrl("time", { stubs: { "./http": controllableHttpStubUrl() } }),
    /stub for "\.\/http" never matched/,
  );

  // The failed load must not be cached as if it had succeeded.
  const time = await import(moduleUrl("time"));
  assert.equal(typeof time.parseTime, "function");
});
