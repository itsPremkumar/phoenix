import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../../src/styles/globals.css", import.meta.url), "utf8");
const tailwind = readFileSync(new URL("../../tailwind.config.cjs", import.meta.url), "utf8");

const SURFACES = ["canvas", "panel", "card", "raised", "overlay"];
const INK = ["primary", "secondary", "tertiary", "disabled"];
const LINES = ["subtle", "default", "strong", "focus"];
const STATUS = ["online", "busy", "attention", "error", "offline", "paused"];
const ACCENTS = ["1", "2", "3", "4", "5", "6", "7", "8"];

test("agent surface, ink and line tokens are defined", () => {
  for (const name of SURFACES) assert.match(css, new RegExp(`--agent-surface-${name}\\s*:`), name);
  for (const name of INK) assert.match(css, new RegExp(`--agent-ink-${name}\\s*:`), name);
  for (const name of LINES) assert.match(css, new RegExp(`--agent-line-${name}\\s*:`), name);
});

test("agent status and accent tokens are defined", () => {
  for (const name of STATUS) assert.match(css, new RegExp(`--agent-status-${name}\\s*:`), name);
  for (const name of ACCENTS) assert.match(css, new RegExp(`--agent-accent-${name}\\s*:`), name);
});

test("tailwind exposes the agent token groups", () => {
  for (const group of ["surface", "ink", "line", "status", "accent"]) {
    assert.match(tailwind, new RegExp(`agent:\\s*{`), "agent color group");
  }
  assert.match(tailwind, /canvas:\s*"hsl\(var\(--agent-surface-canvas\)\)"/);
  assert.match(tailwind, /online:\s*"hsl\(var\(--agent-status-online\)\)"/);
});
