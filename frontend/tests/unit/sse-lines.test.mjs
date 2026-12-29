import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { stubUrl } from "../support/test-modules.mjs";

const source = readFileSync(new URL("../../src/lib/sse-lines.ts", import.meta.url), "utf8");
const { drainSseLines } = await import(stubUrl(source));

test("drains LF, CRLF, and CR delimiters with their exact widths", () => {
  const lines = [];
  const result = drainSseLines("one\ntwo\r\nthree\rfour", true, (line, width) => {
    lines.push({ line, width });
  });

  assert.deepEqual(lines, [
    { line: "one", width: 1 },
    { line: "two", width: 2 },
    { line: "three", width: 1 },
  ]);
  assert.deepEqual(result, { buffer: "four", continueReading: true });
});

test("holds a trailing CR until another chunk arrives", () => {
  const lines = [];
  const result = drainSseLines("event\r", false, (line, width) => {
    lines.push({ line, width });
  });

  assert.deepEqual(lines, []);
  assert.deepEqual(result, { buffer: "event\r", continueReading: true });
});

test("the next chunk completes a CRLF delimiter held from the previous chunk", () => {
  const first = drainSseLines("event\r", false, () => undefined);
  const lines = [];
  const second = drainSseLines(`${first.buffer}\nnext\n`, false, (line, width) => {
    lines.push({ line, width });
  });

  assert.deepEqual(lines, [
    { line: "event", width: 2 },
    { line: "next", width: 1 },
  ]);
  assert.equal(second.buffer, "");
});

test("final drain consumes a trailing CR as a delimiter", () => {
  const lines = [];
  const result = drainSseLines("event\r", true, (line, width) => {
    lines.push({ line, width });
  });

  assert.deepEqual(lines, [{ line: "event", width: 1 }]);
  assert.deepEqual(result, { buffer: "", continueReading: true });
});

test("a consumer can stop after a line without processing later buffered lines", () => {
  const lines = [];
  const result = drainSseLines("end\ndata: ignored\n", false, (line) => {
    lines.push(line);
    return false;
  });

  assert.deepEqual(lines, ["end"]);
  assert.deepEqual(result, { buffer: "data: ignored\n", continueReading: false });
});
