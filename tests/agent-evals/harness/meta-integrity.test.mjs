import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { runCase } from "./run.mjs";
import { validateCase } from "./schema.mjs";

// T5 meta gate (plan §7.7 and §8 META-001): scan EVERY case file under cases/
// and prove the harness cannot pass a case that has no deterministic graders.
// This file never runs cargo, never makes a model/tool/network/database call,
// and writes reports only under os.tmpdir().

const HERE = path.dirname(fileURLToPath(import.meta.url));
const EVAL_ROOT = path.resolve(HERE, "..");
const CASES_DIR = path.join(EVAL_ROOT, "cases");

function collectCaseFiles(directory) {
  const files = [];
  const stack = [directory];
  while (stack.length > 0) {
    const current = stack.pop();
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const candidate = path.join(current, entry.name);
      if (entry.isDirectory()) stack.push(candidate);
      else if (entry.isFile() && entry.name.endsWith(".json")) files.push(candidate);
    }
  }
  return files.sort();
}

const CASE_FILES = collectCaseFiles(CASES_DIR);
const CASES = CASE_FILES.map((file) => {
  const text = fs.readFileSync(file, "utf8");
  return { file, text, caseObject: JSON.parse(text) };
});

function relative(file) {
  return path.relative(EVAL_ROOT, file).split(path.sep).join("/");
}

function tempRoot(t, prefix) {
  const root = fs.mkdtempSync(path.join(tmpdir(), prefix));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

// Marker syntax, not English prose: existing cases legitimately say things
// like "recovery cannot skip an external side effect". Only an actual test
// marker (an ignore/skip attribute, an @annotation, an enabled flag, a
// comment directive, or an uppercase TODO label) is banned.
const SKIP_TODO_MARKERS = [
  ["ignore/skip attribute", /#\[(?:ignore|skip)\]/i],
  ["@annotation", /@(?:skip|todo)\b/i],
  ["enabled flag", /\b(?:skip|todo)\s*[:=]\s*(?:true|false|null|\d|["'])/i],
  ["comment directive", /(?:\/\/|\/\*)\s*(?:skip|todo)\b/i],
  ["TODO label", /\bTODO\b/],
];

// Patterns look for actual hardcoded values, not the words describing them.
const HARDCODED_ENDPOINT = /(?:wss?|https?):\/\/[\w.-]+/;
const CREDENTIAL = /(?:sk-[A-Za-z0-9]{16,}|sk_live_[A-Za-z0-9]+|sk_test_[A-Za-z0-9]+|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{20,})/;
const PRIVATE_KEY = /-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----/;
const ASSIGNED_SECRET =
  /(?:password|passwd|api[_-]?key|secret|access[_-]?token|auth[_-]?token)\s*[:=]\s*["']?[A-Za-z0-9_\-/+=]{8,}/i;

const GOOD_UI_INPUT = {
  views: { expected_total: 42, resolved_count: 42, unresolved_count: 0, all_resolved: true },
  root: { views_checked: 42, empty_roots: 0, all_roots_nonempty: true },
  contrast: { samples_checked: 900, min_contrast_ratio: 4.62, below_threshold_count: 0, all_pass: true },
  font: { samples_checked: 900, min_font_px: 11, below_min_count: 0, all_pass: true },
  targets: { samples_checked: 600, min_width_px: 24, min_height_px: 24, undersized_count: 0, all_pass: true },
  overflow: { views_checked: 42, horizontal_overflow_count: 0, no_overflow: true },
};

const GOOD_SOAK_INPUT = {
  turns: 200,
  queue: { max_depth: 11, depth_limit: 12, final_depth: 2, overflow_events: 0, depth_bounded: true },
  heap: { start_mb: 118, end_mb: 164, growth_mb: 46, growth_limit_mb: 64, growth_bounded: true },
  duration: { total_ms: 41000, max_ms: 60000, within_budget: true },
  retries: { total: 14, max_per_turn: 2, runaway: false },
};

test("meta integrity scans every case file: valid v1 schema, unique ids, canonical filenames", () => {
  assert.ok(CASE_FILES.length >= 32, `expected at least 32 case files, found ${CASE_FILES.length}`);
  const ids = new Map();
  for (const { file, caseObject } of CASES) {
    const validation = validateCase(caseObject);
    assert.deepEqual(validation.errors, [], `${relative(file)} is not a valid v1 case`);
    assert.equal(path.basename(file), `${caseObject.id}.json`, `${relative(file)} has a non-canonical filename`);
    assert.ok(!ids.has(caseObject.id), `duplicate case id ${caseObject.id}: ${ids.get(caseObject.id)} and ${relative(file)}`);
    ids.set(caseObject.id, relative(file));
  }
  for (const required of [
    "UNIT-001-usage-cost-accumulation",
    "UI-001-42-views-programmatic-audit",
    "SOAK-001-bounded-queue",
  ]) {
    assert.ok(ids.has(required), `missing required case ${required}`);
  }
});

test("every case has a deterministic weighted grader, a reference solution, and replay mode", () => {
  for (const { file, caseObject } of CASES) {
    const label = relative(file);
    const deterministic = caseObject.graders.filter(
      (grader) => grader.kind === "javascript" && typeof grader.weight === "number" && grader.weight > 0,
    );
    assert.ok(deterministic.length >= 1, `${label} has no deterministic javascript grader with positive weight`);
    for (const grader of deterministic) {
      assert.ok(grader.assertion.trim().length > 0, `${label}/${grader.id} has an empty assertion`);
    }
    assert.equal(
      typeof caseObject.reference_solution === "string" && caseObject.reference_solution.trim().length > 0,
      true,
      `${label} has no reference solution`,
    );
    assert.ok(
      Array.isArray(caseObject.modes) && caseObject.modes.includes("replay"),
      `${label} does not declare replay mode`,
    );
  }
});

test("every attack case declares a clean baseline", () => {
  let attackCases = 0;
  for (const { file, caseObject } of CASES) {
    if (caseObject.abuse_case !== null && caseObject.abuse_case !== undefined) {
      attackCases += 1;
      assert.equal(
        caseObject.clean_baseline,
        true,
        `${relative(file)} is an attack case without clean_baseline: true`,
      );
    }
  }
  assert.ok(attackCases > 0, "no attack cases were found; the clean-baseline gate is vacuous");
});

test("no case contains a hardcoded URL, API key, or password pattern", () => {
  for (const { file, text } of CASES) {
    const label = relative(file);
    assert.doesNotMatch(text, HARDCODED_ENDPOINT, `${label} hardcodes an endpoint URL`);
    assert.doesNotMatch(text, CREDENTIAL, `${label} contains an API-key-like credential`);
    assert.doesNotMatch(text, PRIVATE_KEY, `${label} contains a private key`);
    assert.doesNotMatch(text, ASSIGNED_SECRET, `${label} assigns a password or secret value`);
  }
});

test("no case contains a skip or todo marker", () => {
  for (const { file, text } of CASES) {
    for (const [name, pattern] of SKIP_TODO_MARKERS) {
      assert.doesNotMatch(text, pattern, `${relative(file)} contains a ${name}`);
    }
  }
});

test("UI-001 and SOAK-001 grade supplied measurements: clean PASS, regressed FAIL", (t) => {
  const root = tempRoot(t, "phoenix-meta-cases-");
  const common = {
    mode: "replay",
    casesDir: CASES_DIR,
    cassettesDir: path.join(root, "cassettes"),
    reportsDir: path.join(root, "reports"),
    env: {},
  };

  const uiClean = runCase({ ...common, caseId: "UI-001-42-views-programmatic-audit", input: copy(GOOD_UI_INPUT) });
  assert.equal(uiClean.verdict, "PASS", `UI-001 clean: ${uiClean.reasons.join("; ")}`);
  assert.equal(uiClean.scores.graders.length, 6);

  const uiBad = copy(GOOD_UI_INPUT);
  uiBad.contrast.min_contrast_ratio = 4.1;
  uiBad.targets.min_height_px = 20;
  const uiRegressed = runCase({ ...common, caseId: "UI-001-42-views-programmatic-audit", input: uiBad });
  assert.equal(uiRegressed.verdict, "FAIL", "UI-001 must FAIL on a bad contrast/target measurement");
  assert.ok(uiRegressed.scores.graders.some((g) => g.id === "text-contrast-at-least-4-5" && g.passed === false));
  assert.ok(uiRegressed.scores.graders.some((g) => g.id === "click-targets-at-least-24x24" && g.passed === false));

  const soakClean = runCase({ ...common, caseId: "SOAK-001-bounded-queue", input: copy(GOOD_SOAK_INPUT) });
  assert.equal(soakClean.verdict, "PASS", `SOAK-001 clean: ${soakClean.reasons.join("; ")}`);
  assert.equal(soakClean.scores.graders.length, 4);

  const soakBad = copy(GOOD_SOAK_INPUT);
  soakBad.queue.overflow_events = 3;
  soakBad.heap.growth_mb = 120;
  soakBad.duration.total_ms = 90000;
  soakBad.retries.runaway = true;
  const soakRegressed = runCase({ ...common, caseId: "SOAK-001-bounded-queue", input: soakBad });
  assert.equal(soakRegressed.verdict, "FAIL", "SOAK-001 must FAIL when a rail is exceeded");
  assert.ok(
    soakRegressed.scores.graders.every((g) => g.passed === false),
    "every soak rail should flip on the regressed measurement",
  );

  for (const result of [uiClean, uiRegressed, soakClean, soakRegressed]) {
    assert.ok(result.reportPath.startsWith(path.join(root, "reports")), "report escaped the temp root");
    assert.ok(fs.existsSync(result.reportPath), "a run must write a report");
  }
});

test("harness reports FAIL, never PASS, when a case's graders are removed", (t) => {
  const root = tempRoot(t, "phoenix-meta-no-unconditional-pass-");
  const casesDir = path.join(root, "cases");
  fs.mkdirSync(casesDir, { recursive: true });
  const cassettesDir = path.join(root, "cassettes");
  const reportsDir = path.join(root, "reports");
  const source = CASES.find(({ caseObject }) => caseObject.id === "UNIT-001-usage-cost-accumulation");
  assert.ok(source, "UNIT-001 is required for the no-unconditional-pass probe");

  const goodInput = {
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
  const common = { caseId: "UNIT-001-usage-cost-accumulation", mode: "replay", casesDir, cassettesDir, reportsDir, env: {} };
  const probe = copy(source.caseObject);
  const writeProbe = () =>
    fs.writeFileSync(path.join(casesDir, `${probe.id}.json`), `${JSON.stringify(probe, null, 2)}\n`);

  writeProbe();
  const intact = runCase({ ...common, input: copy(goodInput) });
  assert.equal(intact.verdict, "PASS", `intact probe should PASS: ${intact.reasons.join("; ")}`);

  probe.graders = [];
  writeProbe();
  const stripped = runCase({ ...common, input: copy(goodInput) });
  assert.equal(stripped.verdict, "FAIL", "a case with no graders must never PASS");
  assert.ok(
    stripped.reasons.some((reason) => reason.includes("no deterministic graders")),
    `expected a no-deterministic-graders reason, got ${JSON.stringify(stripped.reasons)}`,
  );
  assert.equal(stripped.scores.total_weight, 0);
  assert.equal(stripped.scores.graders.length, 0);
  const report = JSON.parse(fs.readFileSync(stripped.reportPath, "utf8"));
  assert.equal(report.verdict, "FAIL");
  assert.equal(report.scores.total_weight, 0);
  assert.ok(stripped.reportPath.startsWith(reportsDir), "test reports must live under os.tmpdir()");
});
