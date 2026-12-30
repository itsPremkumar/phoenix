import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * Pins for the bot profile page's UX defects and the Settings tab's
 * progressive disclosure.
 *
 * Two layers:
 *   1. PURE FUNCTIONS - `buildAgentSummary` (summary strip honesty) and
 *      `settings-disclosure` (which blocks open) are executed directly, so the
 *      wording and the open/closed rule are tested, not just grepped.
 *   2. SOURCE PINS - the wiring that a DOM-less suite cannot render: the back
 *      affordance, the metadata regrouping, the collapsed model editor and the
 *      logs filters that only exist for a viewer that can show lines.
 */

const read = (relative) => {
  try {
    return readFileSync(new URL(relative, import.meta.url), "utf8");
  } catch {
    return "";
  }
};

/** Transpile a dependency-free TS module and run it as CommonJS. */
function instantiate(relative) {
  const source = ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "require", source)(exports, (dependency) => {
    if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
    throw new Error(`Unexpected dependency: ${dependency}`);
  });
  return exports;
}

const hubSections = instantiate("../../src/components/bots/hub/agent-hub-sections.ts");
const disclosure = instantiate("../../src/components/bots/settings/settings-disclosure.ts");

const summary = (overrides = {}) =>
  hubSections.buildAgentSummary({
    tasks: null,
    boardTotal: null,
    successRatePercent: null,
    performanceBasis: null,
    lastActive: null,
    unread: null,
    ...overrides,
  });
const byLabel = (items, label) => items.find((item) => item.label === label);

// ── Summary strip ─────────────────────────────────────────────────────────

test("the tasks tile shows one count, never a different count underneath", () => {
  const tasks = byLabel(summary({ tasks: 0, boardTotal: 3 }), "Tasks");
  assert.equal(tasks.value, "0");
  assert.doesNotMatch(tasks.sub, /\d/, "the subtitle must not carry a second count");
  assert.doesNotMatch(tasks.sub, /board/i, "the board total belongs to the board, not this tile");
  // The board total is not lost: it stays available as a tooltip, and the
  // Board tasks section renders the full fact.
  assert.match(tasks.title ?? "", /3 tasks on the board in total/);
});

test("an unreported task count invents neither a number nor a board total", () => {
  const tasks = byLabel(summary({ tasks: null, boardTotal: 3 }), "Tasks");
  assert.equal(tasks.value, "not reported");
  assert.equal(tasks.title, undefined);
});

test("a success rate with no runs is unknown, never 0%", () => {
  const rate = byLabel(
    summary({ successRatePercent: 0, performanceBasis: "no_runs" }),
    "Success rate",
  );
  assert.equal(rate.value, "no runs yet");
  assert.notEqual(rate.value, "0%");
});

test("an older no-runs sentence is treated the same way", () => {
  const rate = byLabel(
    summary({ successRatePercent: 0, performanceBasis: "no recorded runs - unverified" }),
    "Success rate",
  );
  assert.equal(rate.value, "no runs yet");
});

test("a measured all-failed history still reads 0%", () => {
  const rate = byLabel(summary({ successRatePercent: 0, performanceBasis: null }), "Success rate");
  assert.equal(rate.value, "0%");
});

test("the unread tile says what it counts, not where it was read", () => {
  const unread = byLabel(summary({ unread: 2 }), "Unread");
  assert.equal(unread.value, "2");
  assert.equal(unread.sub, "unread messages");
});

test("an unreported unread count stays unreported", () => {
  const unread = byLabel(summary({ unread: null }), "Unread");
  assert.equal(unread.value, "not reported");
});

// ── Settings disclosure ──────────────────────────────────────────────────

test("a settings block opens by default only when it is configured", () => {
  assert.equal(disclosure.isExpanded(disclosure.initialDisclosure(false)), false);
  assert.equal(disclosure.isExpanded(disclosure.initialDisclosure(true)), true);
});

test("an explicit toggle beats the configured default in both directions", () => {
  const opened = disclosure.toggleDisclosure(disclosure.initialDisclosure(false));
  assert.equal(disclosure.isExpanded(opened), true);

  const closed = disclosure.toggleDisclosure(disclosure.initialDisclosure(true));
  assert.equal(disclosure.isExpanded(closed), false);

  // Toggling back is the operator's choice, not a return to the default.
  assert.equal(disclosure.isExpanded(disclosure.toggleDisclosure(closed)), true);
});

test("the collapsed summary never claims values it does not show", () => {
  assert.match(
    disclosure.disclosureSummary(disclosure.initialDisclosure(false)),
    /not configured/i,
  );
  assert.match(disclosure.disclosureSummary(disclosure.initialDisclosure(true)), /configured/i);
});

// ── Source pins: header, badges, settings wiring ──────────────────────────

const view = read("../../src/components/bots/BotDetailView.tsx");
const header = read("../../src/components/bots/hub/AgentHubHeader.tsx");
const primitives = read("../../src/components/bots/detail-primitives.tsx");
const settingsShell = read("../../src/components/bots/settings/BotSettingsPanel.tsx");
const generalForm = read("../../src/components/bots/settings/GeneralSettingsForm.tsx");
const modelPanel = read("../../src/components/bots/BotModelConfigPanel.tsx");
const logsPanel = read("../../src/components/bots/settings/BotLogsPanel.tsx");

test("the header offers the way back to the roster and keeps Open chat", () => {
  assert.match(header, /aria-label="Breadcrumb"/);
  assert.match(header, /workspaceViewUrl\("bots"\)/);
  assert.match(header, /Open chat/);
});

test("role and department are labelled metadata, not status chips", () => {
  assert.match(header, /Role <span/);
  assert.match(header, /Department(?:\s*\{\s*" "\s*\})?\s*<span/);
  // They no longer share the state row with the lifecycle badge.
  const stateRow = header.slice(header.indexOf("BotStatusBadge"), header.indexOf("Role <span"));
  assert.doesNotMatch(stateRow, /bot\.role|bot\.department/);
});

test("the unverified badge explains what unverified means", () => {
  assert.match(primitives, /No smoke probe has been recorded/);
  assert.match(primitives, /unverified/);
});

test("the settings header keeps internal jargon out and never tags a section as a value", () => {
  assert.doesNotMatch(settingsShell, /The Gateway reported no stored sections/);
  assert.doesNotMatch(settingsShell, />not reported</);
  assert.match(settingsShell, /not set/);
});

test("the General form shows the profile's known values and says where to set the rest", () => {
  assert.match(generalForm, /profile\?\.role/);
  assert.match(generalForm, /profile\?\.department/);
  assert.match(generalForm, /From the bot profile/);
  assert.match(generalForm, /Not set\. Use this field to set it\./);
  // The page passes the profile it already read down to the shell.
  assert.match(
    view,
    /<BotSettingsPanel[\s\S]*?profile=\{bot\}[\s\S]*?profileKnown=\{profile\?\.state === "ok"\}/,
  );
});

test("the model editor body only renders when the disclosure is expanded", () => {
  assert.match(modelPanel, /isExpanded\(disclosure\)/);
  assert.match(modelPanel, /\{expanded && \(/);
  assert.match(modelPanel, /id="bot-model-config-body"/);
  // The whole declared catalogue lives inside that body: while collapsed it
  // is not in the DOM at all (live: 8,629 options, ~266k characters).
  const bodyAt = modelPanel.indexOf('id="bot-model-config-body"');
  const catalogueAt = modelPanel.indexOf("knownModels.map");
  assert.ok(
    bodyAt !== -1 && catalogueAt > bodyAt,
    "the model picker must sit inside the collapsed body",
  );
});

test("the model panel still exposes every control once expanded", () => {
  for (const control of [
    "Primary model",
    "Fallback chain (ordered)",
    "Sampling overrides",
    "Model counselling (consensus)",
    "Mixture of agents (aggregator)",
    "Preview (no save)",
    "Clear overrides",
  ]) {
    assert.ok(modelPanel.includes(control), `missing model control: ${control}`);
  }
});

test("the logs filter grid only renders when the endpoint answers", () => {
  assert.match(logsPanel, /\{!unavailable && \(/);
  assert.match(logsPanel, /BOT_LOG_LEVEL_FILTERS\.map/);
  assert.match(logsPanel, /BOT_LOG_LIMITS\.map/);
});

test("every settings section is still reachable after the collapse", () => {
  // The shell's index is built from NAV_GROUPS plus the registered slots, so
  // no section may disappear when a panel folds.
  for (const label of [
    "General",
    "Instructions",
    "Chat",
    "Memory & Context",
    "Voice",
    "Tools",
    "Plugins",
    "Providers & Keys",
    "Safety & Approvals",
  ]) {
    assert.ok(settingsShell.includes(label), `missing settings section: ${label}`);
  }
});
