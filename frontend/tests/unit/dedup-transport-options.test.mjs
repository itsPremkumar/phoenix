// Characterization tests for the additive transport options.
//
// The defaults must stay byte-for-byte observable: no timeout controller, no
// retry, no rewritten error sentences. Every new behaviour is opt-in so the
// existing apiFetch/http.ts/api.ts call sites keep running unchanged.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const apiClient = await import(moduleUrl("api-client"));
const clock = await import(moduleUrl("time"));
const envelope = await import(moduleUrl("api-envelope"));
const { createApiClient, ApiClientError, createErrorBodyCapture, configuredFetchWithTimeout } =
  apiClient;

// Local mock only — no other fixture is rewritten.
function mockFetch(handler) {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ url, init });
    return handler(url, init, calls.length);
  };
  fetchImpl.calls = calls;
  return fetchImpl;
}

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function hangUntilAbort(init) {
  return new Promise((_resolve, reject) => {
    assert.ok(init.signal instanceof AbortSignal, "a timeout signal must reach fetch");
    if (init.signal.aborted) reject(init.signal.reason ?? new Error("aborted"));
    else
      init.signal.addEventListener(
        "abort",
        () => reject(init.signal.reason ?? new Error("aborted")),
        { once: true },
      );
  });
}

test("default client is unchanged: no timeout signal, original sentences", async () => {
  const mock = mockFetch(() => jsonResponse({ ok: true }));
  const api = createApiClient({ fetch: mock });
  const res = await api("/ping");
  assert.equal(res.status, 200);
  assert.equal(
    "signal" in mock.calls[0].init,
    false,
    "omitting timeoutMs must not create a controller",
  );
  assert.equal(mock.calls[0].init.credentials, "include");
  assert.equal(mock.calls[0].init.redirect, "error");

  const failing = createApiClient({
    fetch: mockFetch(() => jsonResponse({ detail: "boom" }, 500)),
  });
  await assert.rejects(
    () => failing("/ping"),
    (err) => {
      assert.ok(err instanceof ApiClientError);
      assert.equal(err.kind, "http");
      assert.equal(err.message, "Request failed (HTTP 500). boom");
      return true;
    },
  );
});

test("error detail reading cancels a response stream at the byte cap", async () => {
  let cancelled = false;
  const body = new ReadableStream({
    pull(controller) {
      controller.enqueue(new TextEncoder().encode("x".repeat(32 * 1024)));
    },
    cancel() {
      cancelled = true;
    },
  });
  const api = createApiClient({
    fetch: mockFetch(() => new Response(body, { status: 502 })),
    parseBody: "text",
  });

  await assert.rejects(
    () => api("/large-error"),
    (error) => {
      assert.ok(error instanceof ApiClientError);
      assert.equal(error.kind, "http");
      assert.ok(error.detail.length <= 64 * 1024 + "\n[response detail truncated]".length);
      assert.match(error.detail, /\[response detail truncated\]$/);
      return true;
    },
  );
  assert.equal(cancelled, true, "the unread response stream is cancelled at the cap");
});

test("structured error capture bounds body bytes and retained requests", async () => {
  const capture = createErrorBodyCapture((input) => {
    if (String(input).endsWith("/oversized")) {
      return jsonResponse({ issues: ["x".repeat(100 * 1024)] }, 422);
    }
    return jsonResponse({ path: String(input) }, 422);
  });
  const oversizedUrl = "http://phoenix.test/oversized";
  await capture.fetch(oversizedUrl, { method: "PUT" });
  assert.equal(capture.take("PUT", oversizedUrl), null);

  const urls = Array.from({ length: 40 }, (_, index) => `http://phoenix.test/${index}`);
  for (const url of urls) await capture.fetch(url, { method: "PUT" });
  assert.equal(capture.take("PUT", urls[0]), undefined, "old unconsumed entries are evicted");
  assert.deepEqual(capture.take("PUT", urls.at(-1)), { path: urls.at(-1) });
});

test("timeoutMs aborts with timeout kind", async () => {
  const mock = mockFetch((_url, init) => hangUntilAbort(init));
  const api = createApiClient({ fetch: mock, timeoutMs: 15 });
  const started = Date.now();
  await assert.rejects(
    () => api("/slow"),
    (err) => {
      assert.ok(err instanceof ApiClientError);
      assert.equal(err.kind, "timeout");
      assert.equal(err.message, "The request timed out. Try again.");
      return true;
    },
  );
  assert.ok(Date.now() - started >= 10, "the abort really came from the timer");
  assert.ok(mock.calls[0].init.signal.aborted, "fetch saw the aborted signal");
});

test("errorText overrides exact strings for http and network failures", async () => {
  const overrides = {
    timeout: "TIMEOUT OVERRIDE",
    http: "HTTP OVERRIDE",
    network: "NETWORK OVERRIDE",
  };
  const http = createApiClient({
    fetch: mockFetch(() => jsonResponse({ detail: "server said no" }, 503)),
    errorText: overrides,
  });
  await assert.rejects(
    () => http("/x"),
    (err) => {
      assert.ok(err instanceof ApiClientError);
      assert.equal(err.kind, "http");
      assert.equal(err.message, "HTTP OVERRIDE");
      assert.equal(err.detail, "server said no");
      return true;
    },
  );

  const offline = createApiClient({
    fetch: mockFetch(() => {
      throw new Error("offline");
    }),
    errorText: overrides,
  });
  await assert.rejects(
    () => offline("/x"),
    (err) => {
      assert.equal(err.kind, "network");
      assert.equal(err.message, "NETWORK OVERRIDE");
      return true;
    },
  );
});

test("retry count and delay are observed through the mocked fetch", async () => {
  const mock = mockFetch(() => {
    throw new Error("offline");
  });
  const api = createApiClient({ fetch: mock, retry: { count: 2, delayMs: 20 } });
  const started = Date.now();
  await assert.rejects(
    () => api("/x"),
    (err) => err instanceof ApiClientError && err.kind === "network",
  );
  assert.equal(mock.calls.length, 3, "one initial attempt plus two retries");
  assert.ok(Date.now() - started >= 35, "both delays elapsed");
});

test("a successful retry is returned without error", async () => {
  let calls = 0;
  const mock = mockFetch(() => {
    calls += 1;
    return calls < 2 ? Promise.reject(new Error("offline")) : jsonResponse({ ok: true });
  });
  const api = createApiClient({ fetch: mock, retry: { count: 1, delayMs: 0 } });
  const res = await api("/x");
  assert.equal(res.status, 200);
  assert.equal(calls, 2);
});

test("onSessionExpired fires on 401 only when provided", async () => {
  let fired = 0;
  const withHook = createApiClient({
    fetch: mockFetch(() => jsonResponse({ detail: "expired" }, 401)),
    onSessionExpired: () => {
      fired += 1;
    },
  });
  await assert.rejects(
    () => withHook("/x"),
    (err) => err instanceof ApiClientError && err.status === 401,
  );
  assert.equal(fired, 1);

  // No callback configured: the very same 401 must still throw normally.
  const withoutHook = createApiClient({ fetch: mockFetch(() => jsonResponse({}, 401)) });
  await assert.rejects(
    () => withoutHook("/x"),
    (err) => err instanceof ApiClientError && err.status === 401,
  );
});

test("configuredFetchWithTimeout implements the 30s/32s two-attempt policy", async () => {
  const primaryMs = 15;
  const retryMs = 25;
  let attempts = 0;
  const mock = mockFetch((_url, init) => {
    attempts += 1;
    return hangUntilAbort(init);
  });
  const fetchWithTimeout = configuredFetchWithTimeout({
    timeoutMs: primaryMs,
    retryTimeoutMs: retryMs,
    fetch: mock,
  });
  await assert.rejects(
    () => fetchWithTimeout("/slow"),
    (err) => {
      assert.ok(err instanceof ApiClientError);
      assert.equal(err.kind, "timeout");
      assert.equal(
        err.message,
        `Request timed out after ${Math.round((primaryMs + retryMs) / 1000)} seconds.`,
      );
      return true;
    },
  );
  assert.equal(attempts, 2, "the short second attempt was made");
});

test("stampOr applies null, empty and raw fallbacks", () => {
  const { stampOr, absoluteStamp } = clock;
  const good = "2026-09-27T14:32:05.000Z";
  assert.equal(stampOr(good), absoluteStamp(good), "readable values use the normal formatter");

  for (const bad of [null, undefined, "", "not-a-date", 0, NaN]) {
    assert.equal(stampOr(bad), null, `default fallback for ${JSON.stringify(bad)}`);
    assert.equal(stampOr(bad, ""), "", `empty fallback for ${JSON.stringify(bad)}`);
  }
  assert.equal(stampOr("not-a-date", "raw"), "not-a-date");
  assert.equal(stampOr(null, "raw"), "");
  assert.equal(stampOr(123, "raw"), "123");
});

test("api-envelope exposes the canonical nullable scalar aliases", () => {
  assert.equal(envelope.strOrNull, envelope.optStr);
  assert.equal(envelope.numOrNull, envelope.optNum);
  assert.equal(envelope.strOrNull("a"), "a");
  assert.equal(envelope.strOrNull(1), null);
  assert.equal(envelope.numOrNull(7), 7);
  assert.equal(envelope.numOrNull("7"), null);
});
