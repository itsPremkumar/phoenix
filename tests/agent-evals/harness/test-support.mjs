import assert from "node:assert/strict";
import fs from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { resolveCasePath } from "./run.mjs";

export function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

export function readCase(casesDir, id) {
  const casePath = resolveCasePath(casesDir, id);
  assert.ok(casePath, `missing case file for ${id}`);
  return { caseObject: readJson(casePath), casePath };
}

export function copy(value) {
  return JSON.parse(JSON.stringify(value));
}

export function tempRoot(t, prefix) {
  const root = fs.mkdtempSync(path.join(tmpdir(), prefix));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

export function mergeOutcome(good, reverted) {
  const merged = copy(good);
  for (const [dimension, fields] of Object.entries(reverted)) {
    merged[dimension] = { ...merged[dimension], ...fields };
  }
  return merged;
}
