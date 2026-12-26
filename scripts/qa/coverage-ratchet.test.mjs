import test from "node:test";
import assert from "node:assert/strict";
import { compare } from "./coverage-ratchet.mjs";

test("fails when line coverage drops below baseline", () => {
  const result = compare({ lines: 72.1, statements: 72, functions: 70, branches: 60 }, { lines: 73.0, statements: 72, functions: 70, branches: 60 });
  assert.equal(result.ok, false);
  assert.match(result.failures[0], /lines/);
});

test("passes when coverage is equal or higher", () => {
  const result = compare({ lines: 73.0, statements: 80, functions: 70, branches: 60 }, { lines: 73.0, statements: 72, functions: 70, branches: 60 });
  assert.equal(result.ok, true);
});

test("ignores missing baseline keys", () => {
  const result = compare({ lines: 10 }, { lines: 10 });
  assert.equal(result.ok, true);
});
