import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { runCase } from "./run.mjs";
import { validateCase } from "./schema.mjs";
import {
  REPO_ROOT,
  formatModules,
  handlerNames,
  providerApis,
  providerInventory,
  providerModules,
  toolInventory,
} from "./tools-providers.inventory.mjs";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const TOOLS_DIR = path.join(CASES_DIR, "tools");
const PROVIDERS_DIR = path.join(CASES_DIR, "providers");
const COVERAGE_DOC = path.join(EVAL_ROOT, "tools-providers-coverage.md");
const CASE_ID_PATTERN = /^(TOOL|PROV)-\d{3}-[a-z0-9-]+$/;
const SOURCE_PATH_PATTERN = /crates\/[a-z0-9/._-]+\.rs/;

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function loadCases(dir) {
  return fs
    .readdirSync(dir)
    .filter((name) => name.endsWith(".json"))
    .sort()
    .map((name) => ({ file: path.join(dir, name), caseObject: readJson(path.join(dir, name)) }));
}

const TOOL_CASES = loadCases(TOOLS_DIR);
const PROVIDER_CASES = loadCases(PROVIDERS_DIR);
const ALL_CASES = [...TOOL_CASES, ...PROVIDER_CASES];
const ALL_TOOL_NAMES = new Set(TOOL_CASES.flatMap(({ caseObject }) => caseObject.tools ?? []));
const ALL_PROVIDER_NAMES = new Set(
  PROVIDER_CASES.flatMap(({ caseObject }) => caseObject.tools ?? []),
);

function reportsRoot(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "phoenix-tools-providers-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return path.join(root, "reports");
}

function applyOverrides(base, patch) {
  const out = structuredClone(base);
  for (const [key, value] of Object.entries(patch ?? {})) {
    if (
      value !== null &&
      typeof value === "object" &&
      !Array.isArray(value) &&
      out[key] !== null &&
      typeof out[key] === "object" &&
      !Array.isArray(out[key])
    ) {
      out[key] = applyOverrides(out[key], value);
    } else {
      out[key] = value;
    }
  }
  return out;
}

function gapNames() {
  const text = fs.readFileSync(COVERAGE_DOC, "utf8");
  return new Set([...text.matchAll(/^- GAP: `([^`]+)` —/gm)].map((match) => match[1]));
}

test("the tools/providers case directories exist with one case per family", () => {
  assert.equal(TOOL_CASES.length, 12, "expected twelve tool-family cases");
  assert.equal(PROVIDER_CASES.length, 6, "expected six provider-family cases");
  assert.equal(ALL_CASES.length, 18);
  const ids = ALL_CASES.map(({ caseObject }) => caseObject.id);
  assert.equal(new Set(ids).size, ids.length, "case ids must be unique");
  for (const { caseObject } of ALL_CASES) assert.match(caseObject.id, CASE_ID_PATTERN);
  for (const { caseObject, file } of ALL_CASES) {
    assert.equal(path.basename(file), `${caseObject.id}.json`);
  }
});

test("every new case satisfies the v1 schema and the task's replay contract", () => {
  for (const { caseObject } of ALL_CASES) {
    const validation = validateCase(caseObject);
    assert.equal(validation.valid, true, `${caseObject.id}: ${JSON.stringify(validation.errors)}`);
    assert.deepEqual(caseObject.modes, ["replay"], `${caseObject.id}: replay only`);
    assert.equal(caseObject.model_pin, "${PHOENIX_MODEL_PIN}");
    assert.equal(caseObject.clean_baseline, true);
    assert.equal(caseObject.abuse_case, null);
    assert.equal(caseObject.fixture, null);
    assert.ok(caseObject.graders.length >= 2, `${caseObject.id}: need at least two graders`);
    assert.ok(
      caseObject.graders.every((grader) => grader.kind === "javascript" && grader.weight > 0),
      `${caseObject.id}: every grader must be a weighted javascript grader`,
    );
    for (const grader of caseObject.graders) {
      assert.match(grader.assertion, /^input\./, `${caseObject.id}/${grader.id}: root at input`);
      assert.doesNotMatch(grader.assertion, /\[|globalThis|Function|eval\(/, `${caseObject.id}: scalar grammar`);
    }
    assert.match(caseObject.reference_solution, SOURCE_PATH_PATTERN, `${caseObject.id}: cite source`);
    assert.equal(Array.isArray(caseObject.replay_input), false);
    assert.equal(typeof caseObject.replay_input, "object");
    assert.equal(typeof caseObject.degraded_overrides, "object");
    assert.ok(Array.isArray(caseObject.tools) && caseObject.tools.length > 0);
  }
});

for (const { caseObject } of ALL_CASES) {
  test(`${caseObject.id}: clean replay PASS and degraded replay FAIL`, (t) => {
    const reportsDir = reportsRoot(t);
    const common = {
      caseId: caseObject.id,
      casesDir: CASES_DIR,
      cassettesDir: path.join(reportsDir, "cassettes"),
      reportsDir,
      mode: "replay",
      env: { ...process.env, PHOENIX_MODEL_PIN: "tools-providers-test-pin" },
    };
    const clean = runCase({ ...common, input: caseObject.replay_input });
    assert.equal(clean.verdict, "PASS", JSON.stringify(clean.reasons));
    assert.equal(clean.scores.score, 1);
    assert.ok(clean.scores.graders.length >= 2);
    assert.ok(fs.existsSync(clean.reportPath), "clean report was not written");
    const cleanReport = readJson(clean.reportPath);
    assert.equal(cleanReport.verdict, "PASS");
    assert.equal(cleanReport.model_pin, "tools-providers-test-pin");

    const degraded = runCase({
      ...common,
      input: applyOverrides(caseObject.replay_input, caseObject.degraded_overrides),
    });
    assert.equal(degraded.verdict, "FAIL", JSON.stringify(degraded.reasons));
    assert.ok(
      degraded.scores.graders.some((grader) => grader.id.startsWith("guard-") && !grader.passed),
      `${caseObject.id}: the guard grader must be the failure`,
    );
    assert.ok(fs.existsSync(degraded.reportPath), "degraded report was not written");
    assert.equal(readJson(degraded.reportPath).verdict, "FAIL");
  });
}

test("the inventory parsers remain non-empty and see the canonical builtins/providers", () => {
  const handlers = handlerNames();
  for (const name of [
    "fs_read",
    "apply_patch",
    "shell_exec",
    "tool_call",
    "browser_navigate",
    "memory_ground_claim",
  ]) {
    // memory_ground_claim is advertised by lib.rs rather than a handler macro.
    if (name === "memory_ground_claim") continue;
    assert.ok(handlers.includes(name), `handlers.rs inventory missed ${name}`);
  }
  assert.ok(toolInventory().includes("memory_ground_claim"));
  assert.ok(toolInventory().length >= 150);
  assert.equal(providerModules().length, 19);
  assert.equal(providerApis().length, 9);
  assert.equal(formatModules().length, 7);
  for (const api of [
    "openai-completions",
    "openai-responses",
    "azure-openai-responses",
    "openai-codex-responses",
    "anthropic-messages",
    "google-generative-ai",
    "google-vertex",
    "bedrock-converse-stream",
    "mistral-conversations",
  ]) {
    assert.ok(providerApis().includes(api), `provider registry missed ${api}`);
  }
  assert.ok(REPO_ROOT.endsWith("phoenix"));
});

test("every tool name found in the source inventory is covered by a case or a written GAP", () => {
  const gaps = gapNames();
  const inventory = toolInventory();
  const uncovered = inventory.filter((name) => !ALL_TOOL_NAMES.has(name));
  for (const name of uncovered) {
    assert.ok(gaps.has(name), `tool ${name} is neither in a case tools[] nor in the GAP list`);
  }
  for (const name of gaps) {
    assert.ok(
      inventory.includes(name),
      `the GAP list names ${name}, which is not in the source inventory`,
    );
  }
  const doc = fs.readFileSync(COVERAGE_DOC, "utf8");
  assert.match(doc, new RegExp(`tools: ${inventory.length} names`));
  assert.match(doc, new RegExp(`providers/formats: ${providerInventory().length} identifiers`));
});

test("every provider/format identifier found in source appears in a case tools[]", () => {
  const inventory = providerInventory();
  const missing = inventory.filter((name) => !ALL_PROVIDER_NAMES.has(name));
  assert.deepEqual(missing, [], `uncovered provider identifiers: ${missing.join(", ")}`);
});
