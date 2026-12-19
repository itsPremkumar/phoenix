// Field Web Vitals reporting: INP carries its attribution breakdown
// (input delay / processing / presentation) plus the interaction target into
// the bounded debug log, LCP and CLS carry value + rating, and nothing
// sensitive (URL query strings, tokens, prompts) survives redaction.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

const vitalsStubUrl = stubUrl(`
export const registered = { inp: [], lcp: [], cls: [] };
export function onINP(callback) { registered.inp.push(callback); }
export function onLCP(callback) { registered.lcp.push(callback); }
export function onCLS(callback) { registered.cls.push(callback); }
`);

const debugLogUrl = moduleUrl("debug-log");
const { debugLog } = await import(debugLogUrl);
const { registered } = await import(vitalsStubUrl);
const { installPerfReporting } = await import(
  moduleUrl("perf", {
    stubs: { "web-vitals/attribution": vitalsStubUrl, "./debug-log": debugLogUrl },
  })
);

installPerfReporting();

const inpMetric = (attribution) => ({
  name: "INP",
  value: 123.6,
  rating: "needs-improvement",
  attribution,
});

test("installs each metric observer exactly once", () => {
  assert.equal(registered.inp.length, 1);
  assert.equal(registered.lcp.length, 1);
  assert.equal(registered.cls.length, 1);
  installPerfReporting();
  assert.equal(registered.inp.length, 1, "a second install is a no-op");
  assert.equal(registered.lcp.length, 1);
  assert.equal(registered.cls.length, 1);
});

test("INP is logged with its attribution breakdown", () => {
  debugLog.clear();
  registered.inp[0](
    inpMetric({
      interactionTarget: "button#send",
      inputDelay: 10.4,
      processingDuration: 100.6,
      presentationDelay: 12.5,
    }),
  );
  const [entry] = debugLog.recent(1);
  assert.equal(entry.level, "warn");
  assert.equal(entry.message, "vitals.inp");
  assert.deepEqual(JSON.parse(entry.data), {
    value: 124,
    rating: "needs-improvement",
    target: "button#send",
    inputDelay: 10,
    processingDuration: 101,
    presentationDelay: 13,
  });
});

test("LCP and CLS are logged as value plus rating", () => {
  debugLog.clear();
  registered.lcp[0]({ name: "LCP", value: 2500.4, rating: "good" });
  registered.cls[0]({ name: "CLS", value: 0.123, rating: "needs-improvement" });
  const [clsEntry, lcpEntry] = debugLog.recent();
  assert.equal(lcpEntry.level, "info");
  assert.equal(lcpEntry.message, "vitals.lcp");
  assert.deepEqual(JSON.parse(lcpEntry.data), { value: 2500.4, rating: "good" });
  assert.equal(clsEntry.level, "info");
  assert.equal(clsEntry.message, "vitals.cls");
  assert.deepEqual(JSON.parse(clsEntry.data), { value: 0.123, rating: "needs-improvement" });
});

test("an interaction without a target still logs the numeric breakdown", () => {
  debugLog.clear();
  registered.inp[0](inpMetric({ inputDelay: 0, processingDuration: 5.4, presentationDelay: 0 }));
  const [entry] = debugLog.recent(1);
  const payload = JSON.parse(entry.data);
  assert.deepEqual(payload, {
    value: 124,
    rating: "needs-improvement",
    inputDelay: 0,
    processingDuration: 5,
    presentationDelay: 0,
  });
  assert.equal("target" in payload, false, "an absent target is omitted, not logged as a URL");
});

test("sensitive content in the interaction target never reaches the log", () => {
  debugLog.clear();
  registered.inp[0](
    inpMetric({
      interactionTarget:
        'a[href="https://example.com/callback?token=SECRET-CANARY&prompt=PROMPT-CANARY"] button[data-token="sk-CANARYSECRET1234567890"]',
      inputDelay: 1,
      processingDuration: 2,
      presentationDelay: 3,
    }),
  );
  const [entry] = debugLog.recent(1);
  const serialised = JSON.stringify(entry);
  for (const canary of ["SECRET-CANARY", "PROMPT-CANARY", "sk-CANARYSECRET1234567890"]) {
    assert.equal(serialised.includes(canary), false, `${canary} never reaches the log`);
  }
  assert.ok(serialised.includes("https://example.com/callback"), "the URL origin and path survive");
  assert.ok(serialised.includes("[redacted]"), "the token-shaped assignment is redacted");
});
