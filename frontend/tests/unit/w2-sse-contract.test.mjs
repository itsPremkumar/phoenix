// W2: named SSE reconnect policies and the blackboard stream cutover.
//
// The important equivalence here is teardown + frame vocabulary: the memory
// stream still listens to the same three named frames, still forwards errors,
// and its disposer still closes the source — but it now declares NativeAuto so
// nobody adds a manual backoff timer to a stream the browser reopens itself.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { commonJsModule } from "../support/test-modules.mjs";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (relative, module = ts.ModuleKind.ESNext) =>
  ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module },
  }).outputText;

const sse = await import(
  `data:text/javascript;charset=utf-8,${encodeURIComponent(transpile("../../src/lib/sse-channel.ts"))}`
);
const { SSE_RECONNECT_POLICIES, SSE_HEADER_BEARING_EXCEPTIONS, subscribeSseChannel } = sse;

class FakeEventSource {
  static instances = [];
  constructor(url) {
    this.url = url;
    this.listeners = new Map();
    this.onopen = null;
    this.onerror = null;
    this.closed = false;
    FakeEventSource.instances.push(this);
  }
  addEventListener(type, fn) {
    const list = this.listeners.get(type) ?? [];
    list.push(fn);
    this.listeners.set(type, list);
  }
  emit(type, data) {
    for (const fn of this.listeners.get(type) ?? []) fn({ data });
  }
  open() {
    this.onopen?.({ type: "open" });
  }
  error() {
    this.onerror?.({ type: "error" });
  }
  close() {
    this.closed = true;
  }
}

function installFakeEventSource() {
  FakeEventSource.instances = [];
  globalThis.EventSource = FakeEventSource;
}

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

test("the five named policies keep their distinct reconnect contracts", () => {
  assert.deepEqual(SSE_HEADER_BEARING_EXCEPTIONS, ["FetchNoReconnect", "RelayNoReconnect"]);
  const explicit = SSE_RECONNECT_POLICIES.ExplicitBackoff;
  assert.equal(explicit.initialBackoffMs, 1000);
  assert.equal(explicit.maxBackoffMs, 30_000);
  assert.equal(explicit.managedReconnect, true);
  assert.equal(explicit.refetchOnReopen, true);

  const native = SSE_RECONNECT_POLICIES.NativeAuto;
  assert.equal(native.transport, "eventsource");
  assert.equal(native.managedReconnect, false);
  assert.equal(native.closeOnError, false);
  assert.equal(native.refetchOnReopen, false);

  for (const name of ["FetchNoReconnect", "RelayNoReconnect", "HeaderlessFetch"]) {
    const policy = SSE_RECONNECT_POLICIES[name];
    assert.equal(policy.managedReconnect, false, name);
    assert.equal(policy.refetchOnReopen, false, name);
  }
  assert.equal(SSE_RECONNECT_POLICIES.FetchNoReconnect.sendsHeaders, true);
  assert.equal(SSE_RECONNECT_POLICIES.RelayNoReconnect.transport, "relay");
  assert.equal(SSE_RECONNECT_POLICIES.HeaderlessFetch.sendsHeaders, false);
});

test("ExplicitBackoff closes, retries with bounded backoff, and calls onReopen", async () => {
  installFakeEventSource();
  const statuses = [];
  const events = [];
  let reopens = 0;
  const dispose = subscribeSseChannel({
    url: "/api/stream",
    events: ["tick"],
    onEvent: (type, data) => events.push([type, data]),
    onStatus: (status) => statuses.push(status),
    onReopen: () => {
      reopens += 1;
    },
    initialBackoffMs: 5,
    maxBackoffMs: 8,
  });
  const first = FakeEventSource.instances[0];
  first.emit("tick", '{"n":1}');
  assert.deepEqual(events, [["tick", { n: 1 }]]);
  first.error();
  assert.equal(first.closed, true);
  assert.ok(statuses.includes("offline"));
  await wait(20);
  assert.equal(FakeEventSource.instances.length, 2, "a retry was scheduled");
  FakeEventSource.instances[1].open();
  assert.equal(reopens, 1);
  dispose();
  assert.equal(FakeEventSource.instances[1].closed, true);
  const count = FakeEventSource.instances.length;
  await wait(20);
  assert.equal(FakeEventSource.instances.length, count, "teardown cancels retries");
});

test("NativeAuto leaves the source open and never adds a retry timer", async () => {
  installFakeEventSource();
  let reopens = 0;
  let errors = 0;
  const dispose = subscribeSseChannel({
    url: "/api/stream",
    events: ["tick"],
    policy: "NativeAuto",
    onEvent: () => {},
    onReopen: () => {
      reopens += 1;
    },
    onConnectionError: () => {
      errors += 1;
    },
  });
  const source = FakeEventSource.instances[0];
  source.error();
  assert.equal(errors, 1);
  assert.equal(source.closed, false, "the browser owns the reconnect");
  await wait(20);
  assert.equal(FakeEventSource.instances.length, 1, "no manual reconnect");
  source.open();
  assert.equal(reopens, 0, "NativeAuto has no onReopen refetch");
  dispose();
  assert.equal(source.closed, true, "the caller's disposer still closes it");
});

test("the memory blackboard stream keeps its frame names, payloads and teardown", () => {
  installFakeEventSource();
  const sseCjs = commonJsModule("sse-channel");
  const memory = commonJsModule("memory", {
    require: (spec) => {
      if (spec === "./http")
        return {
          get: async () => ({}),
          send: async () => ({}),
          asList: () => [],
          pick: () => null,
        };
      if (spec === "./api-envelope") return stubModuleExports(spec);
      if (spec === "./sse-channel") return sseCjs;
      throw new Error(`unexpected dependency ${spec}`);
    },
  });
  const entries = [];
  const errors = [];
  const dispose = memory.streamBlackboardSection(
    "team/alpha",
    (entry) => entries.push(entry),
    (event) => errors.push(event),
  );
  const source = FakeEventSource.instances[0];
  const names = [...source.listeners.keys()].sort();
  assert.deepEqual(names, ["blackboard_snapshot", "blackboard_update", "error", "message"]);
  assert.equal(
    source.url,
    "/api/memory/substrate/blackboard/team%2Falpha/stream?follow=true",
    "the server streams one snapshot and closes unless follow is requested",
  );
  source.emit("blackboard_snapshot", '{"entries":[{"key":"a"},{"key":"b"}]}');
  source.emit("blackboard_update", '{"key":"c"}');
  assert.deepEqual(entries, [{ key: "a" }, { key: "b" }, { key: "c" }]);
  source.emit("error", '{"message":"the blackboard could not be read","section":"team/alpha"}');
  assert.equal(errors.length, 1, "the server's error frame reaches the caller");
  assert.ok(errors[0] instanceof Error);
  assert.match(errors[0].message, /could not be read/);
  const event = { type: "error" };
  source.onerror(event);
  assert.deepEqual(errors.at(-1), event);
  assert.equal(source.closed, false, "NativeAuto does not close on error");
  dispose();
  assert.equal(source.closed, true);
});
