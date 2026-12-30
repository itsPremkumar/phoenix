import { randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { defineConfig } from "@playwright/test";

// Keep run receipts under the repository's ignored test-results tree. The
// user temp/opencode directory can be readable yet reject Node's mkdir on
// Windows, which prevents even Playwright's --list discovery from starting.
const output = join(
  import.meta.dirname,
  "test-results",
  `phoenix-browser-verification-${randomUUID()}`,
);
mkdirSync(output, { recursive: true });

// The UI smoke spec may target an already-running dev server (Vite on 5173,
// Phoenix API on 8181) through PHOENIX_UI_SMOKE_BASE_URL. There is no
// `webServer` entry: those two processes are started by the developer, and
// this mode only supplies the base URL. Without the variable the isolated
// runtime fixture remains the one e2e backend, exactly as before.
const externalBaseUrl = process.env.PHOENIX_UI_SMOKE_BASE_URL?.trim() || undefined;

export default defineConfig({
  testDir: "./tests/e2e",
  testMatch: "**/*.spec.mjs",
  ...(externalBaseUrl ? {} : { globalSetup: "./tests/e2e/global-setup.mjs" }),
  outputDir: join(output, "artifacts"),
  reporter: [["list"], ["json", { outputFile: join(output, "results.json") }]],
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: true,
  timeout: 90000,
  expect: { timeout: 20000 },
  use: {
    browserName: "chromium",
    // Use an installed Chrome on the supported Windows workstation. CI/Linux
    // uses Playwright's separately installed Chromium; neither reuses a user profile.
    channel: process.platform === "win32" ? "chrome" : undefined,
    ...(externalBaseUrl ? { baseURL: externalBaseUrl } : {}),
    headless: true,
    viewport: { width: 1440, height: 1000 },
    trace: "off", // Traces can contain ephemeral auth tickets; do not publish them.
    screenshot: "only-on-failure",
  },
});
