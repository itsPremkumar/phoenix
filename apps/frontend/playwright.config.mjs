import { defineConfig } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";

const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : join(tmpdir(), "opencode");
const output = join(parent, `phoenix-browser-verification-${randomUUID()}`);
mkdirSync(output, { recursive: true });

export default defineConfig({
  testDir: "./tests/e2e",
  testMatch: "**/*.spec.mjs",
  globalSetup: "./tests/e2e/global-setup.mjs",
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
    headless: true,
    viewport: { width: 1440, height: 1000 },
    trace: "off", // Traces can contain ephemeral auth tickets; do not publish them.
    screenshot: "only-on-failure",
  },
});
