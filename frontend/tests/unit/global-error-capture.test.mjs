// Global error capture contract: `error` and `unhandledrejection` events each
// land as exactly one bounded, redacted debug entry, and the disposer removes
// the very listener functions that were installed.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const mod = await import(moduleUrl("debug-log"));
const { createDebugLog, installGlobalErrorCapture, DEBUG_LOG_CAPACITY } = mod;

const PROMPT_CANARY = "PROMPT-CANARY-DO-NOT-LOG";
const SECRET_CANARY = "sk-CANARYSECRET1234567890";

/** Minimal EventTarget stand-in that records every add/remove call. */
function stubHost() {
  const listeners = new Map();
  const calls = [];
  return {
    listeners,
    calls,
    addEventListener(type, listener) {
      calls.push({ op: "add", type, listener });
      listeners.set(type, listener);
    },
    removeEventListener(type, listener) {
      calls.push({ op: "remove", type, listener });
      listeners.delete(type);
    },
  };
}

test("error and unhandledrejection each record one bounded, redacted entry", () => {
  const log = createDebugLog();
  const host = stubHost();
  installGlobalErrorCapture(host, log);

  host.listeners.get("error")({
    message: `boom token=${SECRET_CANARY} prompt=${PROMPT_CANARY}`,
    filename: `https://example.test/app.js?access_token=${SECRET_CANARY}`,
    lineno: 7,
    colno: 3,
  });
  assert.equal(log.recent().length, 1, "exactly one entry for the error event");

  host.listeners.get("unhandledrejection")({
    reason: new Error(`later token=${SECRET_CANARY}`),
  });
  assert.equal(log.recent().length, 2, "exactly one entry for the rejection event");

  const [rejection, error] = log.recent();
  const serialised = JSON.stringify(log.recent(1000));
  assert.equal(serialised.includes(SECRET_CANARY), false, "secrets never reach the log");
  assert.equal(serialised.includes(PROMPT_CANARY), false, "prompts never reach the log");
  assert.equal(
    serialised.includes("?access_token="),
    false,
    "a URL with query never reaches the log",
  );
  assert.equal(serialised.includes("example.test"), false, "the event URL is never logged at all");

  assert.equal(error.level, "error");
  assert.ok(error.message.includes("boom"));
  assert.ok(error.message.includes("[redacted]"));
  assert.equal("filename" in error, false, "the raw event object is never stored");

  assert.equal(rejection.level, "error");
  assert.equal(rejection.message, "Unhandled rejection");
  assert.equal(typeof rejection.data, "string");

  // The ring stays bounded no matter how noisy the page gets.
  for (let i = 0; i < DEBUG_LOG_CAPACITY + 50; i++) {
    host.listeners.get("error")({ message: `loop ${i}` });
  }
  assert.equal(log.recent(1000).length, DEBUG_LOG_CAPACITY);
  assert.equal(log.recent(1)[0].message, `Uncaught error: loop ${DEBUG_LOG_CAPACITY + 49}`);
});

test("the disposer removes both listeners with the same handler references", () => {
  const log = createDebugLog();
  const host = stubHost();
  const dispose = installGlobalErrorCapture(host, log);
  const installed = new Map(host.listeners);

  dispose();

  assert.equal(host.listeners.size, 0);
  const removals = host.calls.filter((call) => call.op === "remove");
  assert.equal(removals.length, 2);
  assert.equal(removals[0].type, "error");
  assert.equal(removals[0].listener, installed.get("error"), "same error handler reference");
  assert.equal(removals[1].type, "unhandledrejection");
  assert.equal(
    removals[1].listener,
    installed.get("unhandledrejection"),
    "same rejection handler reference",
  );
});
