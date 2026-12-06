#!/usr/bin/env node
/**
 * Compatibility shim for one release. Canonical home:
 * scripts/model-config/generate-model-config.mjs.
 *
 * Importers keep the real module's exports; the CLI forwards argv to the real
 * entry point so its main guard still fires.
 */
import { spawnSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

export * from "./model-config/generate-model-config.mjs";

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const target = fileURLToPath(new URL("./model-config/generate-model-config.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [target, ...process.argv.slice(2)], { stdio: "inherit" });
  process.exit(result.status ?? 1);
}
