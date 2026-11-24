// Emits the `tauri dev` config override from config/endpoints.json.
//
// The tracked tauri.conf.json deliberately has no host/port literals: its
// frontendDist is the local dist folder and its window URL is the relative app
// URL "/". For development against the Phoenix runtime (which serves the UI
// at the `phoenix` endpoint), this script writes a small --config override to
// a gitignored build directory with the URL rebuilt from the single source of
// truth. The generated file is passed with `tauri dev --config <file>`.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const scriptsDir = dirname(fileURLToPath(import.meta.url));
const frontendDir = resolve(scriptsDir, "..");
const endpointsPath = resolve(frontendDir, "../config/endpoints.json");
const baseConfigPath = resolve(frontendDir, "src-tauri/tauri.conf.json");
const outputPath = resolve(frontendDir, "src-tauri/target/tauri.dev.conf.json");

const endpoints = JSON.parse(readFileSync(endpointsPath, "utf8"));
const baseConfig = JSON.parse(readFileSync(baseConfigPath, "utf8"));
const runtimeUrl = `http://${endpoints.host}:${endpoints.phoenix}`;

// Keep every other window setting from the tracked config; only the URL is
// overridden, so the generated dev window still matches the shipped one.
const windows = baseConfig.app.windows.map((window, index) =>
  index === 0 ? { ...window, url: runtimeUrl } : window,
);
const override = {
  build: { frontendDist: runtimeUrl },
  app: { windows },
};

mkdirSync(dirname(outputPath), { recursive: true });
writeFileSync(outputPath, `${JSON.stringify(override, null, 2)}\n`, "utf8");
console.log(`Wrote ${outputPath} (${runtimeUrl})`);
