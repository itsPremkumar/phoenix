#!/usr/bin/env node
/**
 * Tests for the rustc/Clippy JSON diagnostics aggregator.
 *
 * These tests never invoke Cargo: the fixture stream stands in for
 * `cargo check --message-format=json-diagnostic-rendered-ansi`, and the CLI
 * test injects a fake spawn. The real Cargo run is a separate gate step.
 *
 * Run with: node --test --test-concurrency=1 scripts/qa/rust-diagnostics-summary.test.mjs
 */
import assert from "node:assert/strict";
import { EventEmitter } from "node:events";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { Readable } from "node:stream";
import { test } from "node:test";

import {
  crateFromFileName,
  parseDiagnostic,
  parseStream,
  renderSummary,
  run,
  summarizeDiagnostics,
  WORKSPACE_GROUP,
} from "./rust-diagnostics-summary.mjs";

/** One fixture stream: 2 errors with codes, 1 warning with a lint, plus noise. */
const FIXTURE_LINES = [
  "   Compiling phoenix-web v0.1.0 (C:\\Users\\dev\\phoenix\\crates\\hosts\\phoenix-web)",
  JSON.stringify({
    reason: "compiler-message",
    package_id: "phoenix-web 0.1.0",
    message: {
      level: "error",
      code: { code: "E0599", explanation: "no method named `foo`" },
      message: "no method named `foo` found for struct `Widget`",
      spans: [
        {
          file_name: "crates/hosts/phoenix-web/src/lib.rs",
          line_start: 10,
          line_end: 10,
          column_start: 5,
          column_end: 8,
        },
      ],
      children: [],
    },
  }),
  JSON.stringify({ reason: "build-script-executed", package_id: "phoenix-web 0.1.0" }),
  JSON.stringify({
    reason: "compiler-message",
    package_id: "phoenix-sdk-types 0.1.0",
    message: {
      level: "error",
      code: { code: "E0308", explanation: null },
      message: "mismatched types",
      spans: [
        {
          file_name: "crates/contracts/phoenix-sdk-types/src/lib.rs",
          line_start: 3,
          line_end: 3,
          column_start: 1,
          column_end: 2,
        },
      ],
      children: [],
    },
  }),
  JSON.stringify({
    reason: "compiler-message",
    package_id: "phoenix 0.1.0",
    message: {
      level: "warning",
      code: { code: "unused_variables", explanation: null },
      message: "unused variable: `x`",
      spans: [],
      children: [{ level: "help", message: "if this is intentional, prefix it with an underscore" }],
    },
  }),
];

function fixtureStream() {
  return `${FIXTURE_LINES.join("\n")}\n`;
}

function tempRoot() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "phoenix-diagnostics-"));
}

function cleanup(root) {
  fs.rmSync(root, { recursive: true, force: true });
}

/** A ChildProcess stand-in: real readable stdout plus a close event. */
function fakeSpawn({ lines, exitCode = 0 }) {
  const child = new EventEmitter();
  child.stdout = Readable.from(lines.length === 0 ? [] : [`${lines.join("\n")}\n`]);
  child.stderr = Readable.from([]);
  queueMicrotask(() => child.emit("close", exitCode, null));
  return child;
}

test("parseDiagnostic keeps only compiler-message entries and tolerates noise", () => {
  assert.equal(parseDiagnostic(""), null);
  assert.equal(parseDiagnostic("not json"), null);
  assert.equal(parseDiagnostic(JSON.stringify({ reason: "build-finished", success: false })), null);
  const message = parseDiagnostic(FIXTURE_LINES[1]);
  assert.equal(message.level, "error");
  assert.equal(message.code.code, "E0599");
});

test("summarizeDiagnostics groups a fixture stream by level, code and crate", () => {
  const messages = parseStream(fixtureStream());
  assert.equal(messages.length, 3);

  const summary = summarizeDiagnostics(messages);
  assert.equal(summary.total, 3);
  assert.deepEqual(summary.byLevel, { error: 2, warning: 1 });
  assert.deepEqual(summary.byCode, { E0308: 1, E0599: 1, unused_variables: 1 });
  assert.deepEqual(summary.byCrate, {
    [WORKSPACE_GROUP]: 1,
    "crates/contracts/phoenix-sdk-types": 1,
    "crates/hosts/phoenix-web": 1,
  });
  assert.deepEqual(
    summary.diagnostics.map((entry) => [entry.level, entry.code, entry.crate]),
    [
      ["error", "E0599", "crates/hosts/phoenix-web"],
      ["error", "E0308", "crates/contracts/phoenix-sdk-types"],
      ["warning", "unused_variables", WORKSPACE_GROUP],
    ],
  );
  assert.equal(summary.diagnostics[0].explanation, "no method named `foo`");
  assert.equal(summary.diagnostics[0].file, "crates/hosts/phoenix-web/src/lib.rs");
  assert.equal(summary.diagnostics[2].file, null);
});

test("summarizeDiagnostics counts a code-less message under <none>", () => {
  const summary = summarizeDiagnostics([
    { level: "error", code: null, message: "aborting due to 2 previous errors", spans: [] },
  ]);
  assert.deepEqual(summary.byCode, { "<none>": 1 });
  assert.equal(summary.diagnostics[0].code, null);
});

test("parseStream reads the fixture from a file and splits multi-chunk text", () => {
  const root = tempRoot();
  try {
    const file = path.join(root, "fixture.jsonl");
    fs.writeFileSync(file, fixtureStream());
    const text = fs.readFileSync(file, "utf8");
    assert.equal(parseStream(text).length, 3);
    // A trailing partial line without a newline still parses.
    assert.equal(parseStream(FIXTURE_LINES[1]).length, 1);
    // Carriage returns from Windows output are tolerated.
    assert.equal(parseStream(fixtureStream().replaceAll("\n", "\r\n")).length, 3);
  } finally {
    cleanup(root);
  }
});

test("crateFromFileName takes crates/<group>/<crate> and normalizes separators", () => {
  assert.equal(crateFromFileName("crates/hosts/phoenix-web/src/lib.rs"), "crates/hosts/phoenix-web");
  assert.equal(
    crateFromFileName("crates\\contracts\\phoenix-sdk-types\\src\\lib.rs"),
    "crates/contracts/phoenix-sdk-types",
  );
  assert.equal(crateFromFileName("src/main.rs"), WORKSPACE_GROUP);
  assert.equal(crateFromFileName(undefined), WORKSPACE_GROUP);
  assert.equal(crateFromFileName(""), WORKSPACE_GROUP);
});

test("renderSummary prints one table per grouping", () => {
  const table = renderSummary(summarizeDiagnostics(parseStream(fixtureStream())));
  assert.match(table, /total: 3/);
  assert.match(table, /error\s+2/);
  assert.match(table, /warning\s+1/);
  assert.match(table, /E0599\s+1/);
  assert.match(table, /unused_variables\s+1/);
  assert.match(table, /crates\/hosts\/phoenix-web\s+1/);
  assert.match(table, /<workspace>\s+1/);
});

test("run writes target/qa/rust-diagnostics.json and forwards the cargo exit code", async () => {
  const root = tempRoot();
  try {
    const invocations = [];
    const spawnOnce = (exitCode) => (command, args) => {
      invocations.push({ command, args });
      return fakeSpawn({ lines: FIXTURE_LINES, exitCode });
    };

    const exitCode = await run({
      root,
      spawnImpl: spawnOnce(0),
      log: () => {},
      error: () => {},
    });
    assert.equal(exitCode, 0);
    assert.deepEqual(invocations[0], {
      command: "cargo",
      args: [
        "check",
        "--workspace",
        "--all-targets",
        "--locked",
        "-j",
        "1",
        "--message-format=json-diagnostic-rendered-ansi",
      ],
    });

    const out = path.join(root, "target/qa/rust-diagnostics.json");
    const report = JSON.parse(fs.readFileSync(out, "utf8"));
    assert.equal(report.schemaVersion, 1);
    assert.equal(report.total, 3);
    assert.deepEqual(report.byLevel, { error: 2, warning: 1 });

    const failing = await run({
      root,
      spawnImpl: spawnOnce(101),
      log: () => {},
      error: () => {},
    });
    assert.equal(failing, 101);
    const rewritten = JSON.parse(fs.readFileSync(out, "utf8"));
    assert.equal(rewritten.total, 3);
  } finally {
    cleanup(root);
  }
});

test("run reports a spawn failure as exit code 2", async () => {
  const root = tempRoot();
  try {
    const messages = [];
    const exitCode = await run({
      root,
      spawnImpl: () => {
        const child = new EventEmitter();
        child.stdout = Readable.from([]);
        queueMicrotask(() => child.emit("error", new Error("spawn cargo ENOENT")));
        return child;
      },
      log: () => {},
      error: (line) => messages.push(line),
    });
    assert.equal(exitCode, 2);
    assert.match(messages.join("\n"), /cargo check failed to start/);
    assert.equal(fs.existsSync(path.join(root, "target/qa/rust-diagnostics.json")), false);
  } finally {
    cleanup(root);
  }
});
