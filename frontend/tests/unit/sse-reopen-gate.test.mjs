// sse-reopen-gate.test.mjs - MSG-4: a subscription's first open is not a
// reconnect.
//
// subscribeSseChannel reports every successful open through onReopen,
// including the first one. A caller that already read its data when it
// subscribed and whose onReopen re-enters that read creates a subscription
// that re-creates itself forever. `skipFirstOpen` is the shared gate: the
// first open of each subscription is ignored, every later open refetches.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const sse = await import(moduleUrl("sse-channel"));

test("skipFirstOpen ignores the first open and refetches on every later one", () => {
  let refetches = 0;
  const gated = sse.skipFirstOpen(() => {
    refetches += 1;
  });
  gated(); // the subscription's first successful open
  assert.equal(refetches, 0, "the initial read already happened at subscribe time");
  gated(); // a reconnect
  gated(); // another reconnect
  assert.equal(refetches, 2, "each actual reconnect refetches");
});

test("skipFirstOpen keeps one gate per subscription", () => {
  let refetches = 0;
  const count = () => {
    refetches += 1;
  };
  const first = sse.skipFirstOpen(count);
  const second = sse.skipFirstOpen(count);
  first();
  second();
  assert.equal(refetches, 0, "a second subscription's first open is also not a reconnect");
  first();
  assert.equal(refetches, 1);
});
