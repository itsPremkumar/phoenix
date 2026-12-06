#!/usr/bin/env node
/**
 * One entry point for every model-configuration artifact.
 *
 *   node scripts/model-config/model-config.mjs generate [repo-root]
 *   node scripts/model-config/model-config.mjs check    [repo-root]
 *
 * The one-release compatibility shim at scripts/model-config.mjs forwards here.
 *
 * This script owns no rule logic: it runs the two generators in order and
 * stops at the first failure, so a caller (CI or a release step) cannot run
 * half of the pipeline and call it done.
 */
import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "../..");

const MODES = new Set(["generate", "check"]);
const STEPS = [
  ["model-rules", "generate-model-rules.mjs"],
  ["model-config", "generate-model-config.mjs"],
];

const mode = process.argv[2] ?? "check";
const root = process.argv[3] ? path.resolve(process.argv[3]) : ROOT;
if (!MODES.has(mode)) {
  console.error(`model-config: unknown mode \`${mode}\` (expected generate or check)`);
  process.exit(2);
}

for (const [label, script] of STEPS) {
  const args = [path.join(HERE, script)];
  if (mode === "check") args.push("--check");
  args.push(root);
  const result = spawnSync(process.execPath, args, { cwd: root, encoding: "utf8" });
  if (result.status !== 0) {
    if (result.stdout) process.stderr.write(result.stdout);
    if (result.stderr) process.stderr.write(result.stderr);
    console.error(`${label}: failed`);
    process.exit(result.status ?? 1);
  }
  console.log(`${label}: ok`);
}
