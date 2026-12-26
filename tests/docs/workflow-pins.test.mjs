import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { scanWorkflowFiles } from "../../scripts/qa/check-workflow-pins.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

// Scoped workflows for Phase 3 Task 4 pin migration.
// Intentionally excludes production-verification.yml (separate local change).
const SCOPED = [
  ".github/workflows/actionlint.yml",
  ".github/workflows/coverage-report.yml",
  ".github/workflows/dependency-review.yml",
  ".github/workflows/docs-check.yml",
  ".github/workflows/fuzz.yml",
  ".github/workflows/hardcode-check.yml",
  ".github/workflows/release.yml",
  ".github/workflows/security-scan.yml",
].map((p) => path.join(ROOT, p));

test("scoped workflows are pinned to full SHAs and declare permissions", () => {
  const findings = scanWorkflowFiles(SCOPED);
  assert.deepEqual(
    findings,
    [],
    `Expected no workflow-pin findings, got:\n${findings.map((f) => `${f.file}:${f.line}: ${f.message}`).join("\n")}`,
  );
});
