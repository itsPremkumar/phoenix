import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { REQUIRED_FIELDS, validateCase } from "./schema.mjs";

const CASE_PATH = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
  "cases/unit/UNIT-001-usage-cost-accumulation.json",
);

function loadCaseObject() {
  return JSON.parse(fs.readFileSync(CASE_PATH, "utf8"));
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

test("the shipped case is valid against the v1 schema", () => {
  const result = validateCase(loadCaseObject());
  assert.deepEqual(result.errors, []);
  assert.equal(result.valid, true);
  const shipped = loadCaseObject();
  for (const field of REQUIRED_FIELDS) {
    assert.ok(Object.prototype.hasOwnProperty.call(shipped, field), `case omits ${field}`);
  }
});

test("an invalid id fails with the case id and the field name in the error", () => {
  const candidate = copy(loadCaseObject());
  candidate.id = "unit-001-not-uppercase";
  const result = validateCase(candidate);
  assert.equal(result.valid, false);
  const error = result.errors.find((entry) => entry.field === "id");
  assert.ok(error, "expected an error for field id");
  assert.match(error.message, /case unit-001-not-uppercase: field "id"/);
});

test("a negative grader weight fails with the indexed field name", () => {
  const candidate = copy(loadCaseObject());
  candidate.graders[0].weight = -1;
  const result = validateCase(candidate);
  assert.equal(result.valid, false);
  const error = result.errors.find((entry) => entry.field === "graders[0].weight");
  assert.ok(error, "expected an error for field graders[0].weight");
  assert.match(error.message, /field "graders\[0\]\.weight" must be a finite number >= 0/);
});

test("an unsupported mode fails with the indexed field name", () => {
  const candidate = copy(loadCaseObject());
  candidate.modes = ["bogus"];
  const result = validateCase(candidate);
  assert.equal(result.valid, false);
  const error = result.errors.find((entry) => entry.field === "modes[0]");
  assert.ok(error, "expected an error for field modes[0]");
  assert.match(error.message, /field "modes\[0\]"/);
});

test("zero max_steps and missing required fields fail with named fields", () => {
  const zeroSteps = copy(loadCaseObject());
  zeroSteps.max_steps = 0;
  const stepsResult = validateCase(zeroSteps);
  assert.equal(stepsResult.valid, false);
  assert.ok(stepsResult.errors.some((entry) => entry.field === "max_steps"));

  const missing = copy(loadCaseObject());
  delete missing.reference_solution;
  const missingResult = validateCase(missing);
  assert.equal(missingResult.valid, false);
  const error = missingResult.errors.find((entry) => entry.field === "reference_solution");
  assert.ok(error, "expected an error for field reference_solution");
  assert.match(error.message, /field "reference_solution" is required/);
});
