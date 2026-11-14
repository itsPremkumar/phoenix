import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const urls = new Map();
function moduleUrl(relative) {
  if (urls.has(relative)) return urls.get(relative);
  // Paths are `src/lib`-rooted ("phoenix/client.ts", "api-client.ts"), so
  // resolve them against the app's real module root rather than the test dir.
  const file = new URL(`../../src/lib/${relative}`, import.meta.url);
  let source = readFileSync(file, "utf8");
  source = source.replace(/from "(\.[^\"]+)"/g, (_, dependency) => {
    const resolved = new URL(`${dependency}.ts`, file);
    const path = resolved.href.slice(new URL("../../src/lib/", import.meta.url).href.length);
    return `from "${moduleUrl(path)}"`;
  });
  const compiled = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext,
  } }).outputText;
  const url = `data:text/javascript;base64,${Buffer.from(compiled).toString("base64")}`;
  urls.set(relative, url);
  return url;
}

const { phoenixFetch } = await import(moduleUrl("phoenix/client.ts"));
const { createApiClient, ApiClientError } = await import(moduleUrl("api-client.ts"));
const config = await import(moduleUrl("phoenix/config.ts"));

function browser(t, handler) {
  const original = { window: globalThis.window, fetch: globalThis.fetch,
    apiUrl: process.env.PHOENIX_API_URL, token: process.env.PHOENIX_API_TOKEN };
  globalThis.window = { location: { origin: "http://frontend.test", protocol: "http:" } };
  process.env.PHOENIX_API_URL = "http://operator.invalid";
  process.env.PHOENIX_API_TOKEN = "machine-token-must-stay-server-side";
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ url: String(url), init });
    return handler?.(url, init) ?? Response.json({ data: [] });
  };
  t.after(() => {
    globalThis.window = original.window;
    globalThis.fetch = original.fetch;
    for (const [name, value] of [["PHOENIX_API_URL", original.apiUrl], ["PHOENIX_API_TOKEN", original.token]]) {
      if (value === undefined) delete process.env[name]; else process.env[name] = value;
    }
  });
  return { calls, request: createApiClient({ request: phoenixFetch, getCookie: () => "csrf_token=csrf-value" }) };
}

test("the complete SPA transport adds /api once and applies route transforms", async (t) => {
  const { calls, request } = browser(t, () => Response.json({ data: [{ id: "thr_1", title: "Saved" }] }));
  const response = await request("/api/threads?limit=5&tag=one&tag=two");
  assert.equal(calls[0].url, "http://frontend.test/api/threads?limit=5&tag=one&tag=two");
  assert.equal((await response.json()).threads[0].thread_id, "thr_1");
  await request("/scheduled-tasks");
  assert.equal(calls[1].url, "http://frontend.test/api/automations");
});

test("browser requests use cookies, retain CSRF, and never inject the operator credential", async (t) => {
  const { calls, request } = browser(t, () => Response.json({ id: "thr_1" }));
  await request("/api/threads", { method: "POST", headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ metadata: { title: "First" } }) });
  assert.equal(config.phoenixApiToken(), null);
  assert.equal(config.phoenixBaseUrl(), "http://frontend.test");
  assert.equal(calls[0].init.headers.has("authorization"), false);
  assert.equal(calls[0].init.headers.get("x-csrf-token"), "csrf-value");
  assert.equal(calls[0].init.credentials, "include");
  assert.equal(calls[0].init.redirect, "error");
  assert.equal(JSON.parse(calls[0].init.body).title, "First");
});

test("closing a request aborts the actual runtime fetch, not just its envelope", async (t) => {
  let entered;
  const observed = new Promise((done) => { entered = done; });
  const { request } = browser(t, (_url, init) => new Promise((_done, reject) => {
    entered(init.signal);
    init.signal.addEventListener("abort", () => reject(init.signal.reason), { once: true });
  }));
  const controller = new AbortController();
  const pending = request("/api/models", { signal: controller.signal });
  const signal = await observed;
  controller.abort();
  assert.equal(signal.aborted, true);
  await assert.rejects(pending, (error) => error instanceof ApiClientError && error.kind === "stopped");
});

test("an authorization deadline is reported as timeout, not a local user stop", async (t) => {
  const { request } = browser(t, (_url, init) => new Promise((_done, reject) => {
    if (init.signal.aborted) reject(init.signal.reason);
    else init.signal.addEventListener("abort", () => reject(init.signal.reason), { once: true });
  }));
  const controller = new AbortController();
  controller.abort(new DOMException("Deadline exceeded", "TimeoutError"));
  await assert.rejects(request("/api/models", { signal: controller.signal }),
    (error) => error.kind === "timeout" && /timed out/.test(error.message));
});

test("multipart and binary uploads preserve their exact bytes and headers", async (t) => {
  const { calls, request } = browser(t);
  const bytes = Uint8Array.from([0, 255, 128, 13, 10, 42]);
  const form = new FormData();
  form.append("file", new Blob([bytes], { type: "application/octet-stream" }), "fixture.bin");
  await request("/api/threads/thr_1/uploads", { method: "POST", body: form });
  const reconstructed = await new Response(calls[0].init.body, {
    headers: { "content-type": calls[0].init.headers.get("content-type") },
  }).formData();
  assert.deepEqual(new Uint8Array(await reconstructed.get("file").arrayBuffer()), bytes);
  await request("/api/upload", { method: "POST", headers: { "Content-Type": "application/octet-stream" }, body: bytes });
  assert.deepEqual(new Uint8Array(await new Response(calls[1].init.body).arrayBuffer()), bytes);
});

test("missing routes and real server failures remain distinct through the SPA", async (t) => {
  const { request } = browser(t, (url) => String(url).includes("missing")
    ? new Response(null, { status: 404 }) : Response.json({ detail: "Storage unavailable" }, { status: 503 }));
  await assert.rejects(request("/api/missing"), (error) => error.status === 501 && /not implemented/.test(error.detail));
  await assert.rejects(request("/api/failing"), (error) => error.status === 503 && error.detail === "Storage unavailable");
});

test("invalid or cross-origin request paths cannot reach the runtime fetch", async (t) => {
  const { calls } = browser(t);
  for (const path of ["https://external.invalid/api/threads", "//external.invalid/api/threads", "/api/../private", "/api/%2e%2e/private"]) {
    await assert.rejects(phoenixFetch(path), (error) => error.kind === "route");
  }
  assert.equal(calls.length, 0);
});
