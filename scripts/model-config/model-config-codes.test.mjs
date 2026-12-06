import assert from "node:assert/strict";
import test from "node:test";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { checkModelConfig } from "./check-model-config.mjs";
import { PATHS, SPEC } from "./generate-model-config.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const CHECKER = path.join(ROOT, "scripts/model-config/check-model-config.mjs");

/** Codes the JS checker can emit, read from its `add()`/`code:` call sites. */
function jsEmittedCodes() {
  const source = fs.readFileSync(CHECKER, "utf8");
  return new Set([
    ...[...source.matchAll(/add\(\s*"(E_[A-Z_]+)"/g)].map((match) => match[1]),
    ...[...source.matchAll(/code:\s*"(E_[A-Z_]+)"/g)].map((match) => match[1]),
  ]);
}

function declaredCodes() {
  return new Map(SPEC.codes.map((entry) => [entry.code, entry]));
}

test("every code emitted by the JS checker is declared in the spec", () => {
  const declared = declaredCodes();
  for (const code of jsEmittedCodes()) {
    assert.ok(declared.has(code), `JS checker emits ${code}, which is not declared in model-config-invariants.json`);
    assert.ok(
      declared.get(code).engines.includes("js"),
      `${code} is emitted by JS but does not declare the js engine`,
    );
  }
});

test("every spec code marked for JS is emitted by the checker", () => {
  const emitted = jsEmittedCodes();
  for (const entry of SPEC.codes) {
    if (!entry.engines.includes("js")) continue;
    assert.ok(emitted.has(entry.code), `${entry.code} declares the js engine but the checker never emits it`);
  }
});

test("E_LIMIT_INVALID is declared for the JS engine under I8", () => {
  const entry = declaredCodes().get("E_LIMIT_INVALID");
  assert.ok(entry, "E_LIMIT_INVALID must be declared in the spec");
  assert.equal(entry.invariant, "I8");
  assert.deepEqual(entry.engines, ["js"]);
  assert.equal(entry.severity, "error");
  assert.match(entry.message, /limit/);
});

function modelRoot(t, { contextWindow = 128000, maxOutputTokens = 16384 } = {}) {
  const parent = process.env.LOCALAPPDATA
    ? path.join(process.env.LOCALAPPDATA, "Temp/opencode")
    : path.join(tmpdir(), "opencode");
  fs.mkdirSync(parent, { recursive: true });
  const root = fs.mkdtempSync(path.join(parent, "phoenix-model-codes-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));

  const limitLines = [
    contextWindow === null ? null : `context_window = ${contextWindow}`,
    maxOutputTokens === null ? null : `max_output_tokens = ${maxOutputTokens}`,
  ]
    .filter(Boolean)
    .join("\n");
  const modelsToml = [
    "schema_version = 1",
    "",
    "[[models]]",
    'canonical_id = "openai/gpt-4o-mini"',
    'provider = "openai"',
    'upstream_name = "gpt-4o-mini"',
    'display_name = "GPT-4o Mini"',
    limitLines,
    "",
    "[models.cost_per_million]",
    "input = 0.15",
    "output = 0.6",
    "cache_read = 0",
    "cache_write = 0",
    "",
    "[models.capabilities]",
    'text_input = "supported"',
    "",
  ].join("\n");
  const file = path.join(root, PATHS.models);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, modelsToml);
  return root;
}

function limitIssues(root) {
  return checkModelConfig(root, { quiet: true }).issues.filter((issue) => issue.code === "E_LIMIT_INVALID");
}

test("a negative canonical limit fails with E_LIMIT_INVALID", (t) => {
  const issues = limitIssues(modelRoot(t, { contextWindow: -1 }));
  assert.ok(
    issues.some((issue) => issue.message.includes("context_window")),
    `expected an E_LIMIT_INVALID naming context_window, got ${JSON.stringify(issues)}`,
  );
});

test("a missing canonical limit fails with E_LIMIT_INVALID", (t) => {
  const issues = limitIssues(modelRoot(t, { maxOutputTokens: null }));
  assert.ok(
    issues.some((issue) => issue.message.includes("max_output_tokens")),
    `expected an E_LIMIT_INVALID naming max_output_tokens, got ${JSON.stringify(issues)}`,
  );
});

test("zero canonical limits are the allowed unknown sentinel, not E_LIMIT_INVALID", (t) => {
  // Mirrors the Rust validator's allows_zero_as_unknown_canonical_model_limits
  // test: zero is the schema's representation for an unavailable canonical
  // limit, and the shipped authorities carry hundreds of such fields.
  const issues = limitIssues(modelRoot(t, { contextWindow: 0, maxOutputTokens: 0 }));
  assert.deepEqual(issues, []);
});
