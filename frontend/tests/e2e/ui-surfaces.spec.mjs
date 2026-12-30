// UI surface smoke - every migrated surface must actually render and leave a
// screenshot behind. This is the automated form of the owner's rule that a UI
// change is SEEN, not argued about: one visible h1, a main landmark, and no
// uncaught page error per route.
//
// Two ways to run it:
//   - against the already-running dev server (Vite 5173 + Phoenix API 8181):
//       PHOENIX_UI_SMOKE_BASE_URL=http://127.0.0.1:5173 npx playwright test tests/e2e/ui-surfaces.spec.mjs
//   - under the isolated runtime fixture (the default e2e harness): the plain
//       npx playwright test tests/e2e/ui-surfaces.spec.mjs
//     The fixture supplies its own frontend URL and the browser account.
//
// Screenshots land in frontend/test-results/ui-surfaces/<name>.png (the
// gitignored Playwright output tree) and are attached to the report as well.

import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";

const SURFACES = [
  { name: "design-system", path: "/design-system" },
  { name: "overview", path: "/?view=overview" },
  { name: "workforce", path: "/?view=workforce" },
  { name: "messages", path: "/?view=messages" },
  { name: "agent-hub", path: "/bots/copywriter" },
];

const SHOT_DIRECTORY = join(import.meta.dirname, "..", "..", "test-results", "ui-surfaces");

/** The isolated runtime receipt, when this run was started by its global setup. */
function fixture() {
  const path = process.env.PHOENIX_E2E_FIXTURE_PATH;
  if (!path) return null;
  return JSON.parse(readFileSync(path, "utf8"));
}

/** The configured base URL, or the fixture's frontend origin. */
function surfaceUrl(testInfo, path) {
  const configured = testInfo.project.use.baseURL;
  if (typeof configured === "string" && configured.length > 0) {
    return `${configured.replace(/\/+$/, "")}${path}`;
  }
  const owned = fixture();
  if (!owned) {
    throw new Error(
      "No base URL: set PHOENIX_UI_SMOKE_BASE_URL or run under the isolated runtime fixture",
    );
  }
  return `${owned.frontend_url.replace(/\/+$/, "")}${path}`;
}

/**
 * The app mounts behind `BrowserSessionGate`. Under the isolated fixture the
 * gate asks for the fixture account; against a local dev server (auth off) it
 * resolves by itself. A gate that stays up without an account is a real
 * environment failure, reported with its reason instead of a bare timeout.
 */
async function signInIfGated(page) {
  const gate = page.locator("#browser-session-title");
  const owned = fixture();
  if (owned) {
    const email = page.getByLabel("Email", { exact: true });
    await expect(email).toBeVisible({ timeout: 30000 });
    await email.fill(owned.account.email);
    await page.getByLabel("Password", { exact: true }).fill(owned.account.password);
    await page.getByRole("button", { name: /^(Create account and sign in|Sign in)$/ }).click();
    await expect(gate).toBeHidden({ timeout: 30000 });
    return;
  }
  try {
    await expect(gate).toBeHidden({ timeout: 15000 });
  } catch (failure) {
    throw new Error(
      "The app is showing its sign-in gate but this run has no account: " +
        "set PHOENIX_E2E_FIXTURE_PATH or sign in to the server first. " +
        (failure instanceof Error ? failure.message : String(failure)),
    );
  }
}

for (const surface of SURFACES) {
  test(`${surface.name} renders and is captured`, async ({ page }, testInfo) => {
    const pageErrors = [];
    const consoleMessages = [];
    page.on("pageerror", (error) => pageErrors.push(error));
    page.on("console", (message) => consoleMessages.push(`[${message.type()}] ${message.text()}`));

    await page.goto(surfaceUrl(testInfo, surface.path), { waitUntil: "domcontentloaded" });
    await signInIfGated(page);
    // Wait for the page's own h1. The workspace sections are lazy-loaded and a
    // cold Vite dev server compiles them on first request, so this is the one
    // wait in the spec with real headroom; everything after it is immediate.
    await expect(page.locator("h1").first(), "the page's h1").toBeVisible({ timeout: 45000 });

    // Capture before asserting so a failing assertion still has a picture.
    const screenshot = join(SHOT_DIRECTORY, `${surface.name}.png`);
    mkdirSync(SHOT_DIRECTORY, { recursive: true });
    await page.screenshot({ path: screenshot, fullPage: true });
    await testInfo.attach(`${surface.name}.png`, { path: screenshot, contentType: "image/png" });

    // Network-failure console entries are tolerated while the backend is
    // incomplete, but every message is attached so none of them go unseen.
    const consoleLog = consoleMessages.join("\n") || "(no console messages)";
    await testInfo.attach(`${surface.name}-console.txt`, {
      body: consoleLog,
      contentType: "text/plain",
    });
    for (const line of consoleMessages.filter((message) => message.startsWith("[error]"))) {
      console.log(`${surface.name}: ${line}`);
    }

    expect(
      pageErrors.map((error) => error.message),
      "uncaught page errors",
    ).toEqual([]);
    await expect(page.locator("h1:visible"), "exactly one visible h1").toHaveCount(1, {
      timeout: 5000,
    });
    await expect(page.locator("main").first(), "a main landmark").toBeVisible({ timeout: 5000 });
    expect(existsSync(screenshot), `screenshot ${screenshot}`).toBe(true);
  });
}
