// W2: http.ts is a configured createApiClient instance, not a second transport.
//
// The sentences, 401 publication and JSON-or-text parsing are user-visible
// contracts. A hook installed *after* this module is loaded must still be
// honoured — createApiClient resolves `__phoenixFetch__` per request.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (code) => ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
}).outputText;
const toUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const apiClientUrl = toUrl(transpile(read("../../src/lib/api-client.ts")));
const httpSource = read("../../src/lib/http.ts")
  .replace(/from "\.\/api-client"/g, `from "${apiClientUrl}"`);
const http = await import(toUrl(transpile(httpSource)));
const { req, get, send, errMsg, ApiError, DEFAULT_TIMEOUT_MS, SESSION_EXPIRED_EVENT } = http;

function restoreGlobals() {
  delete globalThis.__phoenixFetch__;
  delete globalThis.window;
  delete globalThis.CustomEvent;
  delete globalThis.fetch;
}

test("the default ceiling and sentence are unchanged", () => {
  assert.equal(DEFAULT_TIMEOUT_MS, 60_000);
  assert.match(read("../../src/lib/http.ts"), /Math\.round\(timeoutMs \/ 1000\)/);
  assert.match(read("../../src/lib/http.ts"), /the server may be busy\./);
});

test("a timed-out read throws the exact sentence with status 0", async () => {
  restoreGlobals();
  globalThis.__phoenixFetch__ = (_path, init) => new Promise((_resolve, reject) => {
    init.signal.addEventListener("abort", () => reject(init.signal.reason ?? new Error("aborted")));
  });
  await assert.rejects(
    get("/slow", 1200),
    (error) => error instanceof ApiError && error.status === 0
      && error.message === "Request timed out after 1s — the server may be busy.",
  );
  restoreGlobals();
});

test("401 publishes the session event and errMsg keeps the verdict sentences", async () => {
  restoreGlobals();
  const published = [];
  globalThis.window = { dispatchEvent: (event) => published.push(event) };
  globalThis.CustomEvent = class {
    constructor(type, init) { this.type = type; this.detail = init?.detail; }
  };
  globalThis.__phoenixFetch__ = async () => new Response(JSON.stringify({ detail: "session rejected" }), { status: 401 });

  await assert.rejects(get("/private"), (error) =>
    error instanceof ApiError && error.status === 401 && error.message === "Request failed (HTTP 401). session rejected");
  assert.equal(published.length, 1);
  assert.equal(published[0].type, SESSION_EXPIRED_EVENT);
  assert.equal(published[0].detail.reason, "The backend rejected this browser session.");
  assert.equal(errMsg(new ApiError(401, "x")), "Your session has expired — sign in again to continue.");
  assert.equal(errMsg(new ApiError(403, "x")), "Not allowed — your account lacks permission for this action, or the feature is disabled.");
  assert.equal(errMsg(new ApiError(404, "x")), "Not found — it may have been deleted.");
  assert.equal(errMsg(new ApiError(0, "Network error")), "Network error");
  assert.equal(errMsg("raw string"), "Something went wrong.");
  restoreGlobals();
});

test("success bodies are JSON when possible, verbatim text otherwise", async () => {
  restoreGlobals();
  globalThis.__phoenixFetch__ = async () => new Response('{"ok":true}', { status: 200 });
  assert.deepEqual(await get("/json"), { ok: true });
  globalThis.__phoenixFetch__ = async () => new Response("plain text", { status: 200 });
  assert.equal(await get("/text"), "plain text");
  globalThis.__phoenixFetch__ = async () => new Response("", { status: 200 });
  assert.equal(await get("/empty"), null);
  restoreGlobals();
});

test("a transport failure is still 'Network error' with status 0", async () => {
  restoreGlobals();
  globalThis.__phoenixFetch__ = async () => { throw new Error("socket gone"); };
  await assert.rejects(req("/down"), (error) =>
    error instanceof ApiError && error.status === 0 && error.message === "Network error");
  restoreGlobals();
});

test("send forwards the JSON method/body and both mock styles are honoured", async () => {
  restoreGlobals();
  const calls = [];
  globalThis.__phoenixFetch__ = async (path, init) => {
    calls.push({ path, init });
    return new Response('{"saved":true}', { status: 200 });
  };
  assert.deepEqual(await send("/save", "POST", { a: 1 }), { saved: true });
  assert.equal(calls[0].path, "/save");
  assert.equal(calls[0].init.method, "POST");
  assert.equal(calls[0].init.body, '{"a":1}');
  assert.equal(calls[0].init.headers.get("Content-Type"), "application/json");

  // The global-fetch style: no `__phoenixFetch__`, hook installed after import.
  delete globalThis.__phoenixFetch__;
  let fetched;
  globalThis.fetch = async (url, init) => {
    fetched = { url, init };
    return new Response("from global fetch", { status: 200 });
  };
  assert.equal(await get("/global"), "from global fetch");
  assert.equal(fetched.url, "/api/global");
  restoreGlobals();
});
