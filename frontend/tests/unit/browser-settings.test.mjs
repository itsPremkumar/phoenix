import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

/*
 * Browser settings honesty (`lib/browser-settings.ts`): the panel may only
 * claim a backend the capability report actually marks available, and the
 * server's detail text is shown verbatim. An absent or malformed report
 * claims nothing at all.
 */

const { browserOptions } = await import(moduleUrl("browser-settings"));

const row = (engine, status, detail = "") => ({
  capability: "browser",
  tier: "T0",
  engine,
  status,
  detail,
});
const report = (rows) => ({ rows, voice: { enabled: false }, note: "" });
const byBackend = (options) =>
  Object.fromEntries(options.backends.map((option) => [option.backend, option]));

test("each backend keeps the server's status and detail verbatim", () => {
  const options = browserOptions(
    report([
      row("agent_browser", "available", "agent-browser 0.4.2 (C:\\tools\\agent-browser.exe)"),
      row("obscura", "not_installed", "obscura not found on PATH"),
      row("chrome_cdp", "not_configured", "set browser.chrome_path"),
    ]),
  );
  const summary = byBackend(options);
  assert.deepEqual(summary.agent_browser, {
    backend: "agent_browser",
    status: "available",
    detail: "agent-browser 0.4.2 (C:\\tools\\agent-browser.exe)",
  });
  assert.deepEqual(summary.obscura, {
    backend: "obscura",
    status: "not_installed",
    detail: "obscura not found on PATH",
  });
  assert.deepEqual(summary.chrome_cdp, {
    backend: "chrome_cdp",
    status: "not_configured",
    detail: "set browser.chrome_path",
  });
  assert.equal(options.anyAvailable, true);
});

test("an unrecognized probe status is never promoted to available", () => {
  const options = browserOptions(
    report([row("agent_browser", "probe_failed", "daemon exited with code 1")]),
  );
  const agent = byBackend(options).agent_browser;
  assert.equal(agent.status, "not_configured");
  assert.equal(agent.detail, "daemon exited with code 1");
  assert.equal(options.anyAvailable, false);
});

test("an available row for an engine the UI does not know claims no backend", () => {
  const options = browserOptions(report([row("firefox", "available", "firefox 130")]));
  assert.equal(options.anyAvailable, false);
  for (const option of options.backends) assert.notEqual(option.status, "available");
});

test("an absent or malformed report claims nothing", () => {
  const malformed = [
    undefined,
    null,
    {},
    { rows: "nope" },
    { rows: [null, 42, { engine: 7, status: "available", detail: 9 }] },
  ];
  for (const input of malformed) {
    const options = browserOptions(input);
    assert.equal(options.anyAvailable, false);
    assert.deepEqual(
      options.backends.map((option) => option.status),
      ["not_configured", "not_configured", "not_configured"],
    );
    assert.deepEqual(
      options.backends.map((option) => option.detail),
      ["", "", ""],
    );
  }
});

test("the first row naming a backend wins", () => {
  const options = browserOptions(
    report([row("obscura", "not_installed", "first"), row("obscura", "available", "second")]),
  );
  assert.equal(byBackend(options).obscura.status, "not_installed");
  assert.equal(byBackend(options).obscura.detail, "first");
});

test("detail text is never trimmed or rewritten", () => {
  const detail = "  set browser.agent_browser_binary (or install agent-browser)  ";
  const options = browserOptions(report([row("agent_browser", "not_configured", detail)]));
  assert.equal(byBackend(options).agent_browser.detail, detail);
});
