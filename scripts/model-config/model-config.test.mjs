import assert from "node:assert/strict";
import test from "node:test";
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

test("the unified command runs both generators in check mode", () => {
  const result = spawnSync(process.execPath, ["scripts/model-config/model-config.mjs", "check"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /model-rules: ok/);
  assert.match(result.stdout, /model-config: ok/);
});

test("an unknown mode is refused", () => {
  const result = spawnSync(process.execPath, ["scripts/model-config/model-config.mjs", "publish"], {
    cwd: ROOT,
    encoding: "utf8",
  });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /unknown mode/);
});
