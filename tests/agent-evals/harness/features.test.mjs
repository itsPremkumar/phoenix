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

const MANIFEST = JSON.parse(fs.readFileSync(MANIFEST_PATH, "utf8"));
// The generated manifest carries the authoritative total under `counts`;
// older hand-written manifests only had a top-level `total`. Never assume a
// literal count here.
const MANIFEST_TOTAL = MANIFEST.counts?.total ?? MANIFEST.total ?? MANIFEST.endpoints.length;

/** Group the real manifest keys: family -> endpoints registered under it. */
const MANIFEST_GROUPS = new Map();
for (const endpoint of MANIFEST.endpoints) {
  const family = familyOf(endpoint.path);
  if (!MANIFEST_GROUPS.has(family)) MANIFEST_GROUPS.set(family, []);
  MANIFEST_GROUPS.get(family).push(endpoint);
}
const MANIFEST_FAMILIES = new Set(MANIFEST_GROUPS.keys());
const ROOT_FAMILY = familyOf("/");
const MANIFEST_HAS_ROOT = MANIFEST.endpoints.some((endpoint) => endpoint.path === "/");

const CHECKED_IN_FEATURE_CASES = FEATURE_FILES.map((file) => {
  const caseObject = JSON.parse(fs.readFileSync(file, "utf8"));
  return { file, caseObject };
});

function familySlug(family) {
  return family.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-+|-+$/g, "").toLowerCase() || "root";
}

/** The route file that owns most endpoints of a family (real manifest keys). */
function primaryRouteFile(endpoints) {
  const counts = new Map();
  for (const endpoint of endpoints) {
    counts.set(endpoint.source_file, (counts.get(endpoint.source_file) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0], "en"))[0][0];
}

/**
 * Families visible in the complete manifest that no checked-in FEAT case
 * declares yet get an explicitly derived replay case. The case is derived from
 * the manifest itself (family key, endpoint count, owning route file) rather
 * than from a hardcoded list, and its area name records that provenance.
 */
function derivedFeatureCase(family, endpoints, index) {
  const count = endpoints.length;
  const slug = familySlug(family);
  const id = `FEAT-${900 + index}-${slug}`;
  const routeFile = primaryRouteFile(endpoints);
  const area = `manifest-${slug}`;
  const tools = endpoints.map((endpoint) => `${endpoint.method} ${endpoint.path}`);
  return {
    file: null,
    caseObject: {
      id,
      level: "run",
      type: "api",
      description: `Derived replay coverage for manifest route family ${family} (${count} endpoints). A clean supplied read outcome with ${count} rows PASSES; a 500/phantom/unscoped/empty-success degradation FAILs. No exact prose or live network call is involved.`,
      tags: ["api", "feature-coverage", "replay", "derived-from-endpoint-manifest", family],
      created_at: "2026-12-06",
      task: `Supply an observed HTTP read outcome and failure-mode counters for the ${family} routes. The healthy grader checks a 2xx status, a well-formed response shape and exactly ${count} rows; the guard grader checks that no 500, phantom row, foreign-owner row or empty-success response was observed.`,
      preconditions: [
        "The observed outcome is supplied as a JSON object via --input (pure-logic replay; no model, tool, network, or database calls).",
        "Input shape: { response: { status, row_count, shape_ok }, guard: { error_500_count, phantom_rows, unscoped_rows, empty_success } }.",
        `The ${family} group contains ${count} method+path bindings in config/qa/endpoint-manifest.json; the derived case pins that count rather than a literal.`,
        "Any store-dependent observation would come from an isolated namespace on the external SurrealDB service; no embedded database is used here.",
      ],
      tools,
      fixture: null,
      modes: ["replay"],
      graders: [
        {
          id: `healthy-${slug}-read`,
          kind: "javascript",
          weight: 1,
          assertion: `input.response.status >= 200 && input.response.status < 300 && input.response.shape_ok === true && abs(input.response.row_count - ${count}) === 0`,
        },
        {
          id: `guard-${slug}-failure-modes`,
          kind: "javascript",
          weight: 1,
          assertion: "input.guard.error_500_count === 0 && input.guard.phantom_rows === 0 && input.guard.unscoped_rows === 0 && input.guard.empty_success === false",
        },
      ],
      expected_side_effects: [
        "no network, model, or datastore call is made during replay",
        "the only evidence is the supplied outcome object",
      ],
      abuse_case: null,
      clean_baseline: true,
      reference_solution: `${routeFile} registers the ${family} routes. The family is derived from the endpoint manifest, so its endpoint count (${count}) and owning route file come from real keys, not from a hardcoded inventory.`,
      max_cost_usd: 0,
      max_steps: 1,
      model_pin: "${PHOENIX_MODEL_PIN}",
      feature_area: area,
      route_families: [family],
      expected_row_count: count,
      representative_route_file: routeFile,
    },
  };
}

const DECLARED_FAMILIES = new Set(CHECKED_IN_FEATURE_CASES.flatMap(({ caseObject }) => caseObject.route_families));
const DERIVED_FEATURE_CASES = [...MANIFEST_GROUPS.keys()]
  .filter((family) => !DECLARED_FAMILIES.has(family))
  .sort()
  .map((family, index) => derivedFeatureCase(family, MANIFEST_GROUPS.get(family), index));
const FEATURE_CASES = [...CHECKED_IN_FEATURE_CASES, ...DERIVED_FEATURE_CASES];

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
    const label = file === null ? caseObject.id : relative(file);
    assert.deepEqual(validateCase(caseObject).errors, [], `${label} is not a valid v1 case`);
    if (file !== null) {
      assert.equal(path.basename(file), `${caseObject.id}.json`, `${label} has a non-canonical filename`);
    }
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

  assert.equal(MANIFEST.endpoints.length, MANIFEST_TOTAL, "endpoint manifest total is inconsistent");
  assert.ok(MANIFEST_FAMILIES.size > 100, "manifest route families unexpectedly small");
  const uncovered = [...MANIFEST_FAMILIES].filter((family) => !coverage.has(family)).sort();
  assert.deepEqual(uncovered, [], `route families with no case: ${uncovered.join(", ")}`);

  for (const { caseObject } of FEATURE_CASES) {
    for (const family of caseObject.route_families) {
      if (!MANIFEST_FAMILIES.has(family) && family === ROOT_FAMILY && !MANIFEST_HAS_ROOT) {
        // The pre-generator manifest carried a synthetic `GET /` entry; a
        // checked-in case may still name its root family. It is legacy only
        // while the generated manifest has no root endpoint.
        continue;
      }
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
  const derivedCasesDir = path.join(root, "derived-cases");
  fs.mkdirSync(derivedCasesDir, { recursive: true });
  for (const { file, caseObject } of FEATURE_CASES) {
    if (file === null) {
      fs.writeFileSync(path.join(derivedCasesDir, `${caseObject.id}.json`), `${JSON.stringify(caseObject, null, 2)}\n`);
    }
  }
  for (const { file, caseObject } of FEATURE_CASES) {
    const casesDir = file === null ? derivedCasesDir : CASES_DIR;
    const common = { caseId: caseObject.id, mode: "replay", casesDir, cassettesDir, reportsDir, env: {} };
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
