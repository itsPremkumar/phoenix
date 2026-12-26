import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

test("security scan workflow exists and is blocking", () => {
  const yml = fs.readFileSync(".github/workflows/security-scan.yml", "utf8");
  assert.match(yml, /name:\s*Security scan/);
  assert.match(yml, /pull_request:/);
  assert.match(yml, /push:\s*\n\s*branches:\s*\[main\]/m);
  assert.match(yml, /gitleaks detect/);
  assert.match(yml, /codeql-action\/init@/);
  assert.doesNotMatch(yml, /continue-on-error:\s*true/);
});
