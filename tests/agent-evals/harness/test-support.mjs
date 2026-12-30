import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { resolveCasePath } from "./run.mjs";

export function evalSuitePaths(metaUrl) {
  const harnessDir = path.dirname(fileURLToPath(metaUrl));
  const evalRoot = path.resolve(harnessDir, "..");
  const casesDir = path.join(evalRoot, "cases");
  const unitPath = path.join(casesDir, "unit", "UNIT-001-usage-cost-accumulation.json");
  return { harnessDir, evalRoot, casesDir, unitPath };
}

export function usageCostAccumulationOutcome() {
  return {
    mixed: {
      self: { reported_cost_usd: 0.1, estimated_cost_usd: null },
      other: { reported_cost_usd: null, estimated_cost_usd: 0.05 },
      result: { reported_cost_usd: 0.15, estimated_cost_usd: null },
    },
    both_absent: {
      self: { reported_cost_usd: null, estimated_cost_usd: null },
      other: { reported_cost_usd: null, estimated_cost_usd: null },
      result: { reported_cost_usd: null, estimated_cost_usd: null },
    },
  };
}

export function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

export function readCase(casesDir, id) {
  const casePath = resolveCasePath(casesDir, id);
  assert.ok(casePath, `missing case file for ${id}`);
  return { caseObject: readJson(casePath), casePath };
}

export function assertCaseSourcesContainNoEndpointOrCredential(casesDir, caseIds) {
  const endpoint = /(?:wss?|https?):\/\//;
  const credential =
    /(?:sk-[A-Za-z0-9]{16,}|sk_live_[A-Za-z0-9]+|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{20,}|-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----)/;
  for (const id of caseIds) {
    const { casePath } = readCase(casesDir, id);
    const source = fs.readFileSync(casePath, "utf8");
    assert.doesNotMatch(source, endpoint, `${id} hardcodes an endpoint`);
    assert.doesNotMatch(source, credential, `${id} contains a credential-looking string`);
  }
}

export function assertCaseUsesUnitFieldSet(caseObject, expectedKeys, id) {
  assert.deepEqual(
    Object.keys(caseObject).sort(),
    expectedKeys,
    `${id} must declare the same fields as UNIT-001`,
  );
  assert.equal(caseObject.id, id);
}

export function assertGraderIsDeterministic(grader, id) {
  assert.equal(grader.kind, "javascript", `${id}/${grader.id} must be deterministic`);
  assert.ok(grader.weight > 0, `${id}/${grader.id} needs a positive weight`);
  assert.match(grader.assertion, /input\./, `${id}/${grader.id} must be rooted at input`);
  assert.doesNotMatch(
    grader.assertion,
    /\b(?:globalThis|Function|eval|require|process|fetch)\b/,
    `${id}/${grader.id} uses a forbidden global`,
  );
}

export function assertCaseGradersAreDeterministic(caseObject, id) {
  for (const grader of caseObject.graders) assertGraderIsDeterministic(grader, id);
}

export function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

export function tempRoot(t, prefix) {
  const root = fs.mkdtempSync(path.join(tmpdir(), prefix));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

export function mergeOutcome(good, reverted) {
  const merged = copy(good);
  for (const [dimension, fields] of Object.entries(reverted)) {
    merged[dimension] = { ...merged[dimension], ...fields };
  }
  return merged;
}
