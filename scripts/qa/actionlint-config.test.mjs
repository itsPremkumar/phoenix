import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const versions = JSON.parse(fs.readFileSync("config/versions.json", "utf8"));
const workflow = fs.readFileSync(".github/workflows/actionlint.yml", "utf8");
const runScript = fs.readFileSync("scripts/qa/run-actionlint.mjs", "utf8");

test("config/versions.json pins actionlint to a concrete version", () => {
  assert.equal(typeof versions.actionlint, "string");
  assert.match(versions.actionlint, /^\d+\.\d+\.\d+$/, "actionlint must be a pinned semver");
  assert.notEqual(versions.actionlint, "latest");
});

test("actionlint workflow uses pinned version from config (no floating latest)", () => {
  assert.match(workflow, /actionlint/i);
  assert.doesNotMatch(workflow, /actionlint@latest/i);
  assert.doesNotMatch(workflow, /uses:\s*raven-actions\/actionlint@v\d+\s*$/mi);
  // Workflow should read version from config/versions.json (single source of truth).
  assert.match(workflow, /config\/versions\.json/);
  assert.match(workflow, /actionlint/);
});

test("run-actionlint script reads pinned version from config/versions.json", () => {
  assert.match(runScript, /config\/versions\.json/);
  assert.doesNotMatch(runScript, /latest/i);
  assert.match(runScript, /actionlint/);
});

test("actionlint workflow runs actionlint as a blocking step", () => {
  // Must actually invoke actionlint (runner scans .github/workflows by default).
  assert.match(workflow, /run-actionlint\.mjs/);
  assert.match(workflow, /-color/);
  // No continue-on-error for the lint step/job.
  assert.doesNotMatch(workflow, /continue-on-error:\s*true/i);
});
