// clock.test.mjs - the shared one-second heartbeat.
//
// Two properties matter and neither is visible from source:
//   1. it is ONE interval for every subscriber (the whole reason it exists), and
//   2. it sleeps with the window. A hidden window cannot see a tick, and every
//      duration is derived from timestamps, so one immediate tick on show makes
//      every subscriber correct again - a pause without it would freeze the
//      displayed duration until the next second.
//
// The module owns process-wide timer state, so each test loads a fresh copy.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const reactStub = {
  useState: (init) => [typeof init === "function" ? init() : init, () => {}],
  useEffect: () => {},
};

function loadLib(file, requireStub) {
  const source = ts.transpileModule(
    readFileSync(new URL(`../../src/lib/${file}`, import.meta.url), "utf8"),
    {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.CommonJS,
      },
    },
  ).outputText;
  const m = {};
  new Function("exports", "require", source)(m, requireStub);
  return m;
}

const visibility = loadLib("visibility.ts", (specifier) => {
  throw new Error(`visibility must have no imports, found ${specifier}`);
});

/** A fresh clock instance: module-level listeners and interval state. */
function loadClock() {
  return loadLib("clock.ts", (specifier) => {
    if (specifier === "react") return reactStub;
    if (specifier === "./visibility") return visibility;
    throw new Error(`clock must not import ${specifier}`);
  });
}

/** A minimal `document` with the exact listener registry. */
function fakeDocument() {
  const listeners = new Set();
  return {
    hidden: false,
    addEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.add(listener);
    },
    removeEventListener(type, listener) {
      assert.equal(type, "visibilitychange");
      listeners.delete(listener);
    },
    emit() {
      for (const listener of [...listeners]) listener();
    },
    listenerCount() {
      return listeners.size;
    },
  };
}

function withBrowserGlobals(t, doc) {
  const previous = { document: globalThis.document, window: globalThis.window };
  globalThis.document = doc;
  globalThis.window = globalThis;
  t.after(() => {
    if (previous.document === undefined) delete globalThis.document;
    else globalThis.document = previous.document;
    if (previous.window === undefined) delete globalThis.window;
    else globalThis.window = previous.window;
  });
}

test("one shared tick per second for every subscriber, none while hidden, immediate on show", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const doc = fakeDocument();
  withBrowserGlobals(t, doc);
  const clock = loadClock();
  const first = [];
  const second = [];

  const offFirst = clock.subscribeClock((now) => first.push(now));
  const offSecond = clock.subscribeClock((now) => second.push(now));

  t.mock.timers.tick(1_000);
  assert.equal(first.length, 1, "two subscribers share one interval: one tick, not two");
  assert.equal(second.length, 1);
  assert.equal(first[0], second[0], "both subscribers see the same timestamp");

  // Hidden: the interval is cleared, so five silent seconds add nothing.
  doc.hidden = true;
  doc.emit();
  t.mock.timers.tick(5_000);
  assert.equal(first.length, 1, "a hidden window gets no ticks");
  assert.equal(second.length, 1);

  // Shown again: immediate catch-up, then the cadence resumes.
  doc.hidden = false;
  doc.emit();
  assert.equal(first.length, 2, "showing the window ticks immediately");
  assert.equal(second.length, 2);
  t.mock.timers.tick(1_000);
  assert.equal(first.length, 3);

  offSecond();
  t.mock.timers.tick(1_000);
  assert.equal(first.length, 4);
  assert.equal(second.length, 3, "an unsubscribed listener hears nothing");

  offFirst();
  assert.equal(doc.listenerCount(), 0, "the last unsubscribe removes the visibility listener");
  t.mock.timers.tick(5_000);
  assert.equal(first.length, 4);
});

test("a clock subscribed while hidden starts no interval until the window is shown", (t) => {
  t.mock.timers.enable({ apis: ["setInterval"] });
  const doc = fakeDocument();
  doc.hidden = true;
  withBrowserGlobals(t, doc);
  const clock = loadClock();
  const ticks = [];

  const off = clock.subscribeClock((now) => ticks.push(now));
  t.mock.timers.tick(3_000);
  assert.equal(ticks.length, 0, "a hidden window must never wake the clock");

  doc.hidden = false;
  doc.emit();
  assert.equal(ticks.length, 1);
  t.mock.timers.tick(1_000);
  assert.equal(ticks.length, 2);
  off();
});
