import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

test("dependency review workflow is a blocking PR gate", () => {
  const yml = fs.readFileSync(".github/workflows/dependency-review.yml", "utf8");
  assert.match(yml, /^name:\s*Dependency review/m);
  assert.match(yml, /^on:\s*\n\s+pull_request:\s*$/m);
  assert.match(yml, /actions\/dependency-review-action@[0-9a-f]{40}\s+#\s*v\S+/);
  assert.match(yml, /fail-on-severity:\s*['"]?high['"]?/);
  assert.match(yml, /comment-summary-in-pr:\s*always/);
  assert.doesNotMatch(yml, /continue-on-error:\s*true/);
  assert.match(yml, /^permissions:\s*\n\s+contents:\s*read/m);
});
