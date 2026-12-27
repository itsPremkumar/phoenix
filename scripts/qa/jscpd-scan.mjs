#!/usr/bin/env node
/**
 * Reproducible jscpd duplication scan for the Phoenix repo.
 */
import { spawnSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const args = process.argv.slice(2);
const getArg = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const output = resolve(getArg("--output", join(tmpdir(), "opencode", "jscpd-phoenix-report")));
const scanPath = getArg("--path", ".");
mkdirSync(output, { recursive: true });

const cmd = process.platform === "win32" ? "npx.cmd" : "npx";
const jscpdArgs = [
  "-y",
  "jscpd@5.4.4",
  scanPath,
  "--config",
  ".jscpd.json",
  "--reporters",
  "console,json",
  "--output",
  output,
];
console.log(`Running: ${cmd} ${jscpdArgs.join(" ")}`);
const r = spawnSync(cmd, jscpdArgs, { stdio: "inherit", shell: false });
process.exit(r.status ?? 1);
