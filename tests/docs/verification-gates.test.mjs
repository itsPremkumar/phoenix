import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

test("verification gate doc has required sections", () => {
  const doc = fs.readFileSync("docs/security/verification-gates.md", "utf8");
  for (const heading of [
    "## Local hooks",
    "## CI required checks",
    "## Release checks",
    "## GitHub admin settings",
  ]) {
    assert.match(doc, new RegExp(`^${heading}`, "m"), `missing ${heading}`);
  }
  assert.match(doc, /LEFTHOOK=0/);
  assert.match(doc, /--no-verify/);
});

test("CODEOWNERS exists and routes critical paths", () => {
  const owners = fs.readFileSync(".github/CODEOWNERS", "utf8");
  for (const path of [".github/workflows/", "lefthook.yml", "/scripts/qa/", "/deny.toml"]) {
    assert.match(owners, new RegExp(path.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  }
});
