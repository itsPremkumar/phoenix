// Bounded debug-log contract: the ring buffer keeps at most 200 entries with
// the latest preserved, subscribers see entries until they unsubscribe, and
// Error/object payloads are stringified without prompt or secret content.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const source = readFileSync(new URL("../../src/lib/debug-log.ts", import.meta.url), "utf8");
const code = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
}).outputText;
const mod = await import(`data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`);
const { debugLog, createDebugLog, installDebugLog, DEBUG_LOG_CAPACITY } = mod;

const PROMPT_CANARY = "PROMPT-CANARY-DO-NOT-LOG";
const SECRET_CANARY = "sk-CANARYSECRET1234567890";

test("the ring buffer is capped at 200 entries and keeps the latest", () => {
  const log = createDebugLog();
  for (let i = 0; i < 250; i++) log.error(`e${i}`);
  assert.equal(DEBUG_LOG_CAPACITY, 200);
  assert.equal(log.recent(1000).length, 200);
  assert.equal(log.recent(1)[0].message, "e249", "the latest entry is preserved");
  assert.equal(log.recent()[0].message, "e249");
  assert.equal(log.recent(200).at(-1).message, "e50", "the oldest retained entry is e50");
});

test("the shared debugLog singleton is capped at 200 as well", () => {
  debugLog.clear();
  for (let i = 0; i < 250; i++) debugLog.error(`e${i}`);
  assert.equal(debugLog.recent(1000).length, 200);
  assert.equal(debugLog.recent(1)[0].message, "e249");
  debugLog.clear();
});

test("subscribers receive each level until they unsubscribe", () => {
  const log = createDebugLog();
  const seen = [];
  const unsubscribe = log.subscribe((entry) => seen.push(entry));
  log.info("started");
  log.warn("slow", { ms: 12 });
  log.error("failed");
  unsubscribe();
  log.info("after unsubscribe");
  assert.deepEqual(
    seen.map((e) => [e.level, e.message]),
    [
      ["info", "started"],
      ["warn", "slow"],
      ["error", "failed"],
    ],
  );
  assert.ok(seen.every((e) => typeof e.timestamp === "number"));
  assert.equal(seen[1].data, '{"ms":12}');
});

test("Error payloads are stringified without prompt or secret content", () => {
  const log = createDebugLog();
  log.error("model call failed", new Error(`Bearer ${SECRET_CANARY} prompt=${PROMPT_CANARY}`));
  const [entry] = log.recent(1);
  assert.equal(entry.level, "error");
  assert.ok(entry.data.includes("Error"), "the error name survives stringification");
  assert.equal(entry.data.includes(PROMPT_CANARY), false, "prompt content never reaches the log");
  assert.equal(entry.data.includes(SECRET_CANARY), false, "secret content never reaches the log");
  assert.ok(entry.data.includes("[redacted]"));
});

test("an Error passed as the message is stringified the same way", () => {
  const log = createDebugLog();
  log.error(new Error(`boom token=${SECRET_CANARY}`));
  const [entry] = log.recent(1);
  assert.ok(entry.message.startsWith("Error: boom"));
  assert.equal(entry.message.includes(SECRET_CANARY), false);
  assert.equal(JSON.stringify(entry).includes(PROMPT_CANARY), false);
});

test("object payloads redact prompt/token fields but keep safe fields", () => {
  const log = createDebugLog();
  log.info("context", {
    prompt: PROMPT_CANARY,
    token: SECRET_CANARY,
    nested: { authorization: `Bearer ${SECRET_CANARY}`, retries: 2 },
    note: "kept",
  });
  const [entry] = log.recent(1);
  const serialised = JSON.stringify(entry);
  assert.equal(serialised.includes(PROMPT_CANARY), false);
  assert.equal(serialised.includes(SECRET_CANARY), false);
  assert.ok(serialised.includes("kept"), "non-sensitive fields are preserved");
  assert.ok(serialised.includes("[redacted]"));
});

test("global error and unhandledrejection handlers record into the log", () => {
  const log = createDebugLog();
  const listeners = new Map();
  const fakeWindow = {
    addEventListener: (type, listener) => listeners.set(type, listener),
    removeEventListener: (type) => listeners.delete(type),
  };
  const uninstall = installDebugLog(fakeWindow, log);
  listeners.get("error")({ message: "boom", lineno: 7, colno: 3 });
  listeners.get("unhandledrejection")({ reason: new Error(`later token=${SECRET_CANARY}`) });
  const entries = log.recent();
  assert.equal(entries.length, 2);
  assert.equal(entries[1].message, "Uncaught error (line 7:3): boom");
  assert.equal(entries[0].level, "error");
  assert.equal(entries[0].message, "Unhandled rejection");
  assert.equal(entries[0].data.includes(SECRET_CANARY), false);
  uninstall();
  assert.equal(listeners.has("error"), false);
  assert.equal(listeners.has("unhandledrejection"), false);
});
