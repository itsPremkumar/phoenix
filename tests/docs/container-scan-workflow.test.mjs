import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const workflowPath = ".github/workflows/container-scan.yml";

test("container scan workflow exists with required triggers and permissions", () => {
  const yml = fs.readFileSync(workflowPath, "utf8");
  assert.match(yml, /^name:\s*Container scan/m);
  assert.match(yml, /pull_request:/);
  assert.match(yml, /push:\s*\n\s*branches:\s*\[main\]/m);
  assert.match(yml, /workflow_dispatch:/);
  assert.match(yml, /^permissions:\s*\n\s*contents:\s*read/m);
});

test("container scan workflow builds the production image from config versions", () => {
  const yml = fs.readFileSync(workflowPath, "utf8");
  assert.match(yml, /config\/versions\.json/);
  assert.match(yml, /deploy\/Dockerfile\.production/);
  assert.match(yml, /docker build/);
  assert.doesNotMatch(yml, /docker push/);
  assert.doesNotMatch(yml, /--push\b/);
});

test("container scan workflow runs pinned Trivy scan and fails on HIGH,CRITICAL", () => {
  const yml = fs.readFileSync(workflowPath, "utf8");
  assert.match(yml, /aquasecurity\/trivy-action@[0-9a-f]{40}/);
  assert.match(yml, /severity:\s*HIGH,CRITICAL/);
  assert.match(yml, /exit-code:\s*['"]?1['"]?/);
  assert.match(yml, /ignore-unfixed:\s*false/);
  assert.match(yml, /format:\s*json/);
  assert.doesNotMatch(yml, /continue-on-error:\s*true/);
});

test("container scan workflow uploads JSON report artifact even on failure", () => {
  const yml = fs.readFileSync(workflowPath, "utf8");
  assert.match(yml, /actions\/upload-artifact@[0-9a-f]{40}/);
  assert.match(yml, /if:\s*always\(\)/);
  assert.match(yml, /trivy-report\.json/);
});