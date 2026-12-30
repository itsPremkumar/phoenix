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
  commonJsModule,
  controllableHttpStubUrl,
  controllableStub,
  moduleUrl,
  stubUrl,
} from "../support/test-modules.mjs";

test("stubUrl wraps stub source text as a resolvable data URL", async () => {
  const mod = await import(
    stubUrl(`
    export const answer = 42;
    export function double(value) { return value * 2; }
  `)
  );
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
  assert.deepEqual(await stub.get("/reads", 123), {
    path: "/reads",
    method: "GET",
    payload: undefined,
    timeoutMs: 123,
  });
  assert.deepEqual(await stub.send("/writes", "POST", { ok: true }, 456), {
    path: "/writes",
    method: "POST",
    payload: { ok: true },
    timeoutMs: 456,
  });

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
      {
        id: "gc_1",
        owner_id: "u1",
        created_at: 1760000000.25,
        updated_at: 1760000010,
        objective: "Ship digest",
        status: "active",
      },
    ];
  });

  assert.deepEqual(await goals.listGoalContracts(), [
    {
      id: "gc_1",
      owner_id: "u1",
      created_at: 1760000000.25,
      updated_at: 1760000010,
      objective: "Ship digest",
      status: "active",
    },
  ]);
});

test("moduleUrl wraps stub source text supplied inline", async () => {
  const network = await import(
    moduleUrl("network", {
      stubs: {
        "./http": `
        export async function get(path) {
          if (path !== "/ops/network") throw new Error("unexpected path: " + path);
          return { reported: true, reason: "", state: "online", state_detail: "", allows_network_attempt: true, latency_ms: 7, monitoring: true, observed_age_seconds: 1, targets: [], retry: {}, parked_durability: "installed", parked_sessions: null, last_observation: null, notes: [] };
        }
        export async function send(path, method) { throw new Error("unexpected send: " + method + " " + path); }
      `,
      },
    })
  );

  const status = await network.fetchConnectivity();
  assert.equal(status.state, "online");
  assert.equal(status.latency_ms, 7);
});

test("a stubbed load does not poison the plain module cache", async () => {
  const plainUrl = moduleUrl("network");
  const stubbedUrl = moduleUrl("network", { stubs: { "./http": controllableHttpStubUrl() } });
  assert.match(plainUrl, /^data:text\/javascript;base64,/);
  assert.notEqual(stubbedUrl, plainUrl);
  assert.equal(
    moduleUrl("network"),
    plainUrl,
    "the one-argument form must keep returning the plain module",
  );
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

test("commonJsModule evaluates a lib module as CommonJS and returns its exports", () => {
  const time = commonJsModule("time");
  assert.equal(time.parseTime(1760000000), 1760000000000);
  assert.equal(time.parseTime(null), null);
});

test("commonJsModule supplies require stubs and refuses an unknown specifier", async () => {
  const goals = commonJsModule("goals", {
    require: {
      "./http": {
        get: async (path) => {
          assert.equal(path, "/goals/contracts");
          return [
            {
              id: "gc_1",
              owner_id: "u1",
              created_at: 1760000000.25,
              updated_at: 1760000010,
              objective: "Ship digest",
              status: "active",
            },
          ];
        },
        send: async () => {
          throw new Error("unexpected send");
        },
        asList: (body, keys) =>
          Array.isArray(body)
            ? body
            : keys.flatMap((key) => (Array.isArray(body?.[key]) ? body[key] : [])),
        pick: (obj, keys, fallback) =>
          keys.map((key) => obj?.[key]).find((value) => value !== undefined && value !== null) ??
          fallback,
      },
    },
  });

  assert.deepEqual(await goals.listGoalContracts(), [
    {
      id: "gc_1",
      owner_id: "u1",
      created_at: 1760000000.25,
      updated_at: 1760000010,
      objective: "Ship digest",
      status: "active",
    },
  ]);

  assert.throws(
    () => commonJsModule("goals"),
    /commonJsModule\("goals"\): no require stub for "\.\/http"/,
  );
});

test("commonJsModule accepts a require function", () => {
  const requested = [];
  const memory = commonJsModule("memory", {
    require: (specifier) => {
      requested.push(specifier);
      if (specifier === "./http")
        return {
          get: async () => ({}),
          send: async () => ({}),
          asList: () => [],
          pick: () => null,
        };
      if (specifier === "./api-envelope")
        return { asRecord: (value) => value ?? {}, optBool: () => null, optNum: () => null };
      if (specifier === "./sse-channel") return { subscribeSseChannel: () => () => {} };
      throw new Error(`unexpected dependency ${specifier}`);
    },
  });

  assert.deepEqual(requested.sort(), ["./api-envelope", "./http", "./sse-channel"]);
  assert.equal(typeof memory.streamBlackboardSection, "function");
});

test("commonJsModule injects globals as free variables", async () => {
  let fetched = 0;
  const menu = commonJsModule("model-menu", {
    globals: {
      fetch: async () => {
        fetched += 1;
        return {
          ok: true,
          json: async () => ({ providers: [{ id: "p1", label: "Provider", tier: "free" }] }),
        };
      },
    },
  });

  assert.equal(fetched, 1, "the module's import-time read must use the injected fetch");
  await menu.loadQuotaClaims();
  assert.deepEqual(menu.QUICK_KEY_PROVIDERS, [{ id: "p1", label: "Provider", tier: "free" }]);
});
