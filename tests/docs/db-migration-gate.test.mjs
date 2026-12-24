import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const WORKFLOW = ".github/workflows/hardcode-check.yml";
const ALLOWLIST = "config/db-migration-lint-allowlist.json";

test("hardcode-check workflow runs DB migration destructive-statement lint (blocking)", () => {
  const wf = fs.readFileSync(WORKFLOW, "utf8");
  assert.match(wf, /DB migration destructive-statement lint \(blocking\)/);
  assert.match(
    wf,
    /node scripts\/qa\/db-migration-smoke\.mjs --lint --migrations-dir crates\/platform\/storage\/phoenix-storage-schema\/migrations --allowlist config\/db-migration-lint-allowlist\.json/,
  );
  // Guard against accidental non-blocking wiring.
  assert.doesNotMatch(
    wf,
    /DB migration destructive-statement lint[\s\S]{0,200}continue-on-error:\s*true/,
  );
});

test("DB migration lint allowlist exists and is a reviewed allow-array", () => {
  const raw = fs.readFileSync(ALLOWLIST, "utf8");
  const parsed = JSON.parse(raw);
  assert.equal(typeof parsed, "object");
  assert.ok(Array.isArray(parsed.allow), "allowlist.allow must be an array");
  assert.ok(parsed.allow.length > 0, "allowlist must not be empty");
  for (const entry of parsed.allow) {
    assert.equal(typeof entry.file, "string");
    assert.equal(typeof entry.rule, "string");
    assert.ok(entry.file.endsWith(".surql"), `file must be .surql: ${entry.file}`);
    assert.match(entry.rule, /^(DROP|REMOVE|DELETE|TRUNCATE)_?[A-Z_]*$/);
    assert.equal(typeof entry.reason, "string", `reason required for ${entry.file}:${entry.rule}`);
    assert.ok(entry.reason.length > 10, `reason must be descriptive for ${entry.file}:${entry.rule}`);
  }
});
