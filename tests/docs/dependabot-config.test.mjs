import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

test("dependabot config covers cargo, frontend, and github actions", () => {
  const text = fs.readFileSync(".github/dependabot.yml", "utf8");
  assert.match(text, /package-ecosystem:\s*"cargo"/);
  assert.match(text, /package-ecosystem:\s*"bun"/);
  assert.match(text, /package-ecosystem:\s*"github-actions"/);
  assert.match(text, /directory:\s*"\/frontend"/);
});
