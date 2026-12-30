// bot-model-config-view.test.mjs — the wiring of the per-bot model panel.
//
// The client contract (routes, verbs, CSRF, envelope mapping, the 422 issue
// list) is `bot-model-config.test.mjs`. These assertions are the WIRING and
// the rendered honesty claims, read from the real component sources:
//
//   * the panel is reachable — mounted on the bot detail page, which is the
//     one surface that is per-bot and full-detail;
//   * it renders the four states distinctly (loading / failed-with-reason /
//     present / unsaved), so a failed read never looks like an empty config;
//   * a rejected save shows the SERVER's issues per field, not a status line;
//   * Preview never saves;
//   * the picker is driven by the server's `known_models`, and an unreported
//     list is disclosed rather than rendered as an empty dropdown;
//   * Clear is behind an explicit confirm.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const panel = read("../../src/components/bots/BotModelConfigPanel.tsx");
const detail = read("../../src/components/bots/BotDetailView.tsx");
const client = read("../../src/lib/bot-model-config.ts");
const sharedSettings = read("../../src/components/bots/settings/settings-panel-shared.tsx");

// ------------------------------------------------------------- reachability

test("the panel is mounted on the bot detail page, not orphaned", () => {
  // The panel is deferred into its own chunk; the pin is the dynamic wiring,
  // not a static import.
  assert.match(
    detail,
    /const BotModelConfigPanel = dynamic\(\s*\(\) => import\("\.\/BotModelConfigPanel"\)\.then\(\(m\) => \(\{ default: m\.BotModelConfigPanel \}\)\)/,
  );
  assert.match(detail, /<BotModelConfigPanel\s+name=\{name\}/);
  // It must receive the plain profile model so the hint can name what applies
  // when the override is empty — otherwise the panel would hide the fallback.
  assert.match(detail, /<BotModelConfigPanel[^>]*botModel=\{/);
});

test("the panel reads the real per-bot routes through the shared client", () => {
  for (const fn of [
    "fetchBotModelConfig",
    "saveBotModelConfig",
    "clearBotModelConfig",
    "previewBotModelConfig",
  ]) {
    assert.match(panel, new RegExp(`\\b${fn}\\b`), `the panel must call ${fn}`);
  }
  // The client itself must not reach for a different transport or borrow the
  // roster client: this surface has exactly four routes of its own.
  assert.match(client, /createCapturedApiClient\(/);
  assert.doesNotMatch(client, /from "\.\/bots"|from "\.\/bot-detail"|fetchBots/);
});

// ------------------------------------------------------------- the four states

test("loading, failure and readiness are four distinct renderings", () => {
  assert.match(panel, /renderSettingsPanelLoadState\(phase/);
  assert.match(sharedSettings, /phase\.kind === "loading"/);
  assert.match(sharedSettings, /phase\.kind === "error"/);
  // A failed read must quote the gateway, never render an empty form.
  assert.match(panel, /errorTitle: "Could not load the model configuration\."/);
  assert.match(panel, /loadingMessage: "Loading the model configuration/);
  assert.match(sharedSettings, /The gateway said:/);
  // Unsaved work is announced rather than silently diverging from the server.
  assert.match(panel, /Unsaved changes/);
  assert.match(panel, /In sync with the Gateway/);
});

test("a stored block the server rejects says so and names every issue", () => {
  assert.match(panel, /The stored block is invalid/);
  assert.match(panel, /the plain\s*<code>model<\/code>\s*field\s+applies/);
  assert.match(panel, /issues\.map\(/, "every issue must be rendered, not just the first");
  assert.match(panel, /issue\.field/);
  assert.match(panel, /issue\.message/);
  // Severity is preserved rather than flattened to one colour.
  assert.match(panel, /severity === "warning"/);
});

test("a rejected save surfaces the Gateway's issues instead of a status line", () => {
  assert.match(panel, /ModelConfigValidationError/);
  assert.match(panel, /setIssues\(err\.issues\)/);
  assert.match(panel, /The Gateway rejected this configuration/);
  // And it must not swallow a non-validation failure into the same bucket.
  assert.match(panel, /setActionError\(errMsg\(err\)\)/);
});

// ---------------------------------------------------------------- honesty

test("Preview is labelled as not saving and Save is gated on real changes", () => {
  assert.match(panel, /Preview \(no save\)/);
  assert.match(panel, /Preview — nothing has been saved/);
  assert.match(panel, /disabled=\{!dirty \|\| busy !== null\}/);
  assert.match(panel, /draftsEqual\(state\.draft, state\.saved\)/);
});

test("the picker is driven by the server's known models and discloses an unreported list", () => {
  assert.match(panel, /knownModels === null/);
  assert.match(panel, /did not report the declared model list/);
  assert.match(panel, /No models are declared in config\.yaml models\[\]/);
  // An existing value that is no longer declared is offered back rather than
  // silently dropped from the options — otherwise the panel would read blank.
  assert.match(panel, /\(not declared\)/);
  assert.match(panel, /knownModels\.map\(/);
});

test("the resolved plan shows provenance, the ladder and the server's own limits", () => {
  assert.match(panel, /plan\.primary_source/);
  assert.match(panel, /plan\.fallbacks_source/);
  assert.match(panel, /plan\.counsel_source/);
  assert.match(panel, /plan\.mixture_source/);
  assert.match(panel, /plan\.sampling_source/);
  assert.match(panel, /view\.resolved\.precedence\.join\(" > "\)/);
  assert.match(panel, /limits\.max_fallbacks/);
  assert.match(panel, /limits\.mixture_strategies\.join\("\/"\)/);
  // Limits cap the editors, so the UI cannot offer what the server refuses.
  assert.match(panel, /max=\{limits\?\.max_fallbacks \?\? 5\}/);
  assert.match(panel, /max=\{limits\?\.max_counsel_members \?\? 5\}/);
  assert.match(panel, /max=\{limits\?\.max_mixture_references \?\? 8\}/);
});

test("a panel left off by default reads as off, with the reason", () => {
  // Both optional features use one disclosure shell for their cost warning,
  // disabled state and checkbox behavior. Their draft updates remain separate.
  const sharedStart = panel.indexOf("function OptionalModelFeaturePanel");
  const sharedEnd = panel.indexOf("/** Ordered fallback rows", sharedStart);
  assert.notEqual(sharedStart, -1, "the optional feature shell must be defined");
  assert.notEqual(sharedEnd, -1, "the optional feature shell must have a clear boundary");
  const sharedShell = panel.slice(sharedStart, sharedEnd);
  assert.match(sharedShell, /checked=\{enabled\}/);
  assert.match(sharedShell, /onEnabledChange\(event\.currentTarget\.checked\)/);
  assert.match(sharedShell, /off by default, spends nothing while off/);
  assert.match(sharedShell, /\{enabled \? children : null\}/);
  assert.equal((panel.match(/<OptionalModelFeaturePanel\b/g) ?? []).length, 2);

  const counselStart = panel.indexOf('label="Model counselling (consensus)"');
  const counselEnd = panel.indexOf("</OptionalModelFeaturePanel>", counselStart);
  const counselPanel = panel.slice(counselStart, counselEnd);
  assert.match(counselPanel, /enabled=\{draft\.counsel\.enabled\}/);
  assert.match(counselPanel, /counsel: \{ \.\.\.d\.counsel, enabled \}/);
  assert.match(counselPanel, /items=\{draft\.counsel\.members\}/);
  assert.match(counselPanel, /draft\.counsel\.rounds/);
  assert.match(counselPanel, /draft\.counsel\.quorum/);
  assert.match(counselPanel, /draft\.counsel\.effort/);

  const mixtureStart = panel.indexOf('label="Mixture of agents (aggregator)"');
  const mixtureEnd = panel.indexOf("</OptionalModelFeaturePanel>", mixtureStart);
  const mixturePanel = panel.slice(mixtureStart, mixtureEnd);
  assert.match(mixturePanel, /enabled=\{draft\.mixture\.enabled\}/);
  assert.match(mixturePanel, /mixture: \{ \.\.\.d\.mixture, enabled \}/);
  assert.match(mixturePanel, /items=\{draft\.mixture\.references\}/);
  assert.match(mixturePanel, /draft\.mixture\.aggregator/);
  assert.match(mixturePanel, /draft\.mixture\.strategy/);
  assert.match(mixturePanel, /draft\.mixture\.max_workers/);
});

test("stored keys this build cannot edit are listed, not silently kept", () => {
  // Keys the editor does not understand still round-trip on save; the panel
  // must say they are there so the operator is not surprised by a save that
  // preserves what the screen never showed.
  assert.match(panel, /draft\.extra/);
  assert.match(panel, /Preserved keys \(read-only\)/);
  assert.match(panel, /written back unchanged on save/);
});

test("clearing overrides is an explicit two-step destructive action", () => {
  assert.match(panel, /setConfirmClear\(true\)/);
  assert.match(panel, /Confirm clear/);
  assert.match(panel, /variant="danger"/);
  assert.match(panel, /Remove this bot&apos;s block entirely/);
  // The confirm must be reset on a fresh read, or the next open starts armed.
  assert.match(panel, /setConfirmClear\(false\)/);
});

test("a disabled action states why rather than implying a pending state", () => {
  assert.match(panel, /disabled=\{!dirty \|\| busy !== null\}/);
  assert.match(panel, /title=\{dirty \? undefined : "No changes to save\."\}/);
  assert.match(panel, /The server refuses more than \$\{max\}\./);
});
