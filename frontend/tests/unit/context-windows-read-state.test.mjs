// context-windows-read-state.test.mjs — UX3-20: the context-windows header kept
// saying "Reading..." beside the error of a read that had already failed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const panel = readFileSync(
  new URL("../../src/components/sections/ContextWindowsPanel.tsx", import.meta.url),
  "utf8",
);

test("the header reports the failure instead of an endless read", () => {
  assert.match(panel, /error\s*\?\s*"The context-window policy could not be read/);
  assert.match(panel, /windows === null\s*\?\s*"Reading the context-window policy…"/);
  // The old unconditional one-liner is gone.
  assert.doesNotMatch(
    panel,
    /\{windows === null \? "Reading the context-window policy…" : windowSummaryText\(windows\)\}/,
  );
});
