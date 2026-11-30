import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { runCase } from "./run.mjs";
import { validateCase } from "./schema.mjs";

// Exhaustive HTTP-surface coverage gate for the FEAT-* replay cases.
// This file reads the endpoint manifest instead of hardcoding a list of
// feature areas: adding a new route family without a case FAILs the gate.
// Replay is pure logic; reports go only to os.tmpdir(). No cargo, no network,
// no model call, and no embedded database is involved.

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const REPO_ROOT = path.resolve(EVAL_ROOT, "../..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");
const FEATURES_DIR = path.join(CASES_DIR, "features");
const MANIFEST_PATH = path.join(REPO_ROOT, "config/qa/endpoint-manifest.json");

/** Same family key the coverage map uses: first two non-empty path segments. */
function familyOf(routePath) {
  const parts = String(routePath).split("/").filter(Boolean);
  return `${parts[0] ?? "undefined"}/${parts[1] ?? ""}`;
}

/** Extract route families from a case's tools list (used for legacy cases). */
function familiesFromTools(tools) {
  const families = new Set();
  for (const tool of Array.isArray(tools) ? tools : []) {
    const match = /\/(?:api|v1)\/[A-Za-z0-9_.-]+/.exec(tool);
    if (match) families.add(familyOf(match[0]));
  }
  return families;
}

const FEATURE_FILES = fs
  .readdirSync(FEATURES_DIR, { withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith(".json"))
  .map((entry) => path.join(FEATURES_DIR, entry.name))
  .sort();

const FEATURE_CASES = FEATURE_FILES.map((file) => {
  const caseObject = JSON.parse(fs.readFileSync(file, "utf8"));
  return { file, caseObject };
});

const MANIFEST = JSON.parse(fs.readFileSync(MANIFEST_PATH, "utf8"));
const MANIFEST_FAMILIES = new Set(MANIFEST.endpoints.map((endpoint) => familyOf(endpoint.path)));

function tempRoot(t, prefix) {
  const root = fs.mkdtempSync(path.join(tmpdir(), prefix));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function relative(file) {
  return path.relative(EVAL_ROOT, file).split(path.sep).join("/");
}

function cleanInput(caseObject) {
  return {
    response: {
      status: 200,
      row_count: caseObject.expected_row_count,
      shape_ok: true,
    },
    guard: {
      error_500_count: 0,
      phantom_rows: 0,
      unscoped_rows: 0,
      empty_success: false,
    },
  };
}

function degradedInput() {
  return {
    response: { status: 500, row_count: 0, shape_ok: false },
    guard: { error_500_count: 2, phantom_rows: 1, unscoped_rows: 1, empty_success: true },
  };
}

test("every FEAT case is a valid v1 replay case with the required contract", () => {
  assert.ok(FEATURE_CASES.length > 0, "no feature cases were found");
  const ids = new Set();
  for (const { file, caseObject } of FEATURE_CASES) {
    assert.deepEqual(validateCase(caseObject).errors, [], `${relative(file)} is not a valid v1 case`);
    assert.equal(path.basename(file), `${caseObject.id}.json`, `${relative(file)} has a non-canonical filename`);
    assert.ok(!ids.has(caseObject.id), `duplicate case id ${caseObject.id}`);
    ids.add(caseObject.id);

    assert.deepEqual(caseObject.modes, ["replay"], `${caseObject.id} must be replay-only`);
    assert.equal(caseObject.model_pin, "${PHOENIX_MODEL_PIN}", `${caseObject.id} must use the model pin placeholder`);
    assert.equal(caseObject.clean_baseline, true, `${caseObject.id} must declare a clean baseline`);
    assert.equal(caseObject.abuse_case, null, `${caseObject.id} must not be an attack case`);
    assert.equal(caseObject.fixture, null, `${caseObject.id} must be pure logic with no fixture`);
    assert.equal(typeof caseObject.feature_area, "string", `${caseObject.id} has no feature area`);
    assert.ok(
      Array.isArray(caseObject.route_families) && caseObject.route_families.length > 0,
      `${caseObject.id} declares no route families`,
    );

    const deterministic = caseObject.graders.filter(
      (grader) => grader.kind === "javascript" && grader.weight > 0,
    );
    assert.ok(deterministic.length >= 2, `${caseObject.id} needs at least two weighted JavaScript graders`);
    assert.ok(caseObject.graders.every((grader) => grader.kind === "javascript"), `${caseObject.id} has a non-JavaScript grader`);

    const health = deterministic.find((grader) => grader.id.startsWith("healthy-"));
    const guard = deterministic.find((grader) => grader.id.startsWith("guard-"));
    assert.ok(health, `${caseObject.id} has no healthy-response grader`);
    assert.ok(guard, `${caseObject.id} has no failure-mode guard grader`);
    assert.match(health.assertion, /^input\.response\./, `${caseObject.id} health grader is not rooted at input.response`);
    assert.ok(health.assertion.includes("abs("), `${caseObject.id} health grader must use abs() for its row-count check`);
    assert.match(guard.assertion, /^input\.guard\./, `${caseObject.id} guard is not rooted at input.guard`);
    assert.doesNotMatch(health.assertion + guard.assertion, /\[/, `${caseObject.id} must not use computed indexing`);
    assert.doesNotMatch(health.assertion + guard.assertion, /\?/, `${caseObject.id} must not use ternaries`);
    for (const grader of deterministic) {
      assert.ok(
        grader.assertion.includes("input.") && !grader.assertion.includes("=>"),
        `${caseObject.id}/${grader.id} is outside the scalar assertion grammar`,
      );
    }
    assert.ok(
      /No exact prose/.test(caseObject.description),
      `${caseObject.id} must state that no exact-prose assertion is used`,
    );
  }
});

test("reference solutions name a real route file that exists in the repository", () => {
  for (const { caseObject } of FEATURE_CASES) {
    const match = /crates\/[A-Za-z0-9_./-]+\.rs/.exec(caseObject.reference_solution);
    assert.ok(match, `${caseObject.id} reference_solution names no Rust route file`);
    assert.equal(fs.existsSync(path.join(REPO_ROOT, match[0])), true, `${caseObject.id} names a missing route file ${match[0]}`);
    assert.ok(
      caseObject.representative_route_file === match[0],
      `${caseObject.id} representative_route_file disagrees with its reference solution`,
    );
  }
});

test("every distinct route family in the endpoint manifest is covered by a case", () => {
  const coverage = new Map();
  for (const { caseObject } of FEATURE_CASES) {
    for (const family of caseObject.route_families) {
      if (!coverage.has(family)) coverage.set(family, new Set());
      coverage.get(family).add(caseObject.id);
    }
  }
  // Legacy cases count too: the four HTTP-route areas they touch are real
  // pre-existing coverage, recorded here so the map stays honest.
  const stack = [CASES_DIR];
  while (stack.length > 0) {
    const directory = stack.pop();
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      const candidate = path.join(directory, entry.name);
      if (entry.isDirectory()) stack.push(candidate);
      else if (entry.isFile() && entry.name.endsWith(".json")) {
        const legacy = JSON.parse(fs.readFileSync(candidate, "utf8"));
        for (const family of familiesFromTools(legacy.tools)) {
          if (!coverage.has(family)) coverage.set(family, new Set());
          coverage.get(family).add(legacy.id);
        }
      }
    }
  }

  assert.equal(MANIFEST.endpoints.length, MANIFEST.total, "endpoint manifest total is inconsistent");
  assert.ok(MANIFEST_FAMILIES.size > 100, "manifest route families unexpectedly small");
  const uncovered = [...MANIFEST_FAMILIES].filter((family) => !coverage.has(family)).sort();
  assert.deepEqual(uncovered, [], `route families with no case: ${uncovered.join(", ")}`);

  for (const { caseObject } of FEATURE_CASES) {
    for (const family of caseObject.route_families) {
      assert.ok(MANIFEST_FAMILIES.has(family), `${caseObject.id} declares unknown route family ${family}`);
    }
  }
});

test("every feature area derived from the manifest has at least one case", () => {
  // The expected area set is derived from the manifest families through the
  // area assignments declared by the cases, not from a hardcoded area list.
  // A newly added manifest family with no case falls back to its own family
  // name, which is not a covered area, so the gate fails until it is mapped.
  const familyToArea = new Map();
  for (const { caseObject } of FEATURE_CASES) {
    for (const family of caseObject.route_families) familyToArea.set(family, caseObject.feature_area);
  }
  const expectedAreas = new Set([...MANIFEST_FAMILIES].map((family) => familyToArea.get(family) ?? family));
  const coveredAreas = new Set(FEATURE_CASES.map(({ caseObject }) => caseObject.feature_area));
  assert.equal(coveredAreas.size, FEATURE_CASES.length, "each feature area must have exactly one FEAT case");
  for (const area of expectedAreas) {
    assert.ok(coveredAreas.has(area), `feature area ${area} derived from the manifest has no case`);
  }
  assert.ok(expectedAreas.size >= 25, `expected at least 25 feature areas, got ${expectedAreas.size}`);
});

test("each feature case PASSES on clean input and FAILs naming a grader on degraded input", (t) => {
  const root = tempRoot(t, "phoenix-features-");
  const cassettesDir = path.join(root, "cassettes");
  const reportsDir = path.join(root, "reports");
  for (const { caseObject } of FEATURE_CASES) {
    const common = { caseId: caseObject.id, mode: "replay", casesDir: CASES_DIR, cassettesDir, reportsDir, env: {} };
    const clean = runCase({ ...common, input: cleanInput(caseObject) });
    assert.equal(clean.verdict, "PASS", `${caseObject.id} clean: ${clean.reasons.join("; ")}`);
    assert.ok(clean.scores.graders.length >= 2, `${caseObject.id} did not grade two graders`);
    assert.ok(clean.scores.graders.every((grader) => grader.passed), `${caseObject.id} clean grader failure`);
    assert.equal(clean.scores.total_weight, 2, `${caseObject.id} expected two weighted graders`);

    const degraded = runCase({ ...common, input: degradedInput() });
    assert.equal(degraded.verdict, "FAIL", `${caseObject.id} must FAIL on a degraded observation`);
    const named = degraded.reasons.filter((reason) => /^grader /.test(reason));
    assert.ok(named.length > 0, `${caseObject.id} FAIL did not name a grader: ${JSON.stringify(degraded.reasons)}`);
    assert.ok(
      degraded.scores.graders.every((grader) => grader.passed === false),
      `${caseObject.id} both graders should flip on the degraded observation`,
    );

    for (const result of [clean, degraded]) {
      assert.ok(result.reportPath.startsWith(reportsDir), `${caseObject.id} report escaped os.tmpdir()`);
      assert.equal(fs.existsSync(result.reportPath), true, `${caseObject.id} did not write a report`);
    }
  }
});
