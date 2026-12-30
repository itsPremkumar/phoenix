// teamops-design.test.mjs - the Team Ops operations console.
//
// Two kinds of evidence:
//   1. The pure view helpers are loaded from the REAL section module and
//      asserted on their actual return values (three kill-switch states, four
//      summary tiles that never turn an unknown into 0/OFF).
//   2. Source pins for the wiring no Node render can observe: every ops read
//      and action is still imported and called, no raw-JSON <pre> survives,
//      every card keeps a retry path, and the destructive controls only open
//      through ConfirmDialog.
//
// The section is transpiled to a data: URL exactly like the other component
// harnesses in this directory, with its imports pointed at real modules or
// faithful stubs.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";
import { createKanbanModuleUrl } from "../support/kanban-test-client.mjs";
import { lucideReactUrl as lucideUrl } from "../support/lucide-entry.mjs";
import {
  controllableHttpStubUrl,
  initialLoadStubUrl,
  moduleUrl,
  pendingFeedbackModuleUrl,
} from "../support/test-modules.mjs";
import { rewriteLibImports } from "../support/transitive-import-stubs.mjs";

const require = createRequire(import.meta.url);
const resolve = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const SECTION = "../../src/components/sections/TeamOpsSection.tsx";
const source = read(SECTION);
// The operations console (summary strip, six cards, stop/pause/handoff/match)
// now lives in its own module; the pins below follow the code, not the path.
const consoleSource = read("../../src/components/teamops/ops-console.tsx");

const transpile = (src, extra = {}) =>
  ts.transpileModule(src, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, ...extra },
  }).outputText;
const toUrl = (code) =>
  `data:text/javascript;base64,${Buffer.from(code, "utf8").toString("base64")}`;
const load = (code) => import(toUrl(code));

/**
 * Resolve a relative import from the section to a data URL.
 *
 * The section is loaded as a data: module, which has no hierarchical base to
 * resolve `./teamops/<panel>` against. Each local module is transpiled and
 * rewritten with the same import map as the section itself, recursively.
 */
const LOCAL_DIR = "../../src/components/teamops/";
const localUrls = new Map();
function localUrl(specifier) {
  const name = specifier.replace(/^\.\//, "");
  if (localUrls.has(name)) return localUrls.get(name);
  for (const extension of [".tsx", ".ts"]) {
    let text;
    try {
      text = read(`${LOCAL_DIR}${name}${extension}`);
    } catch {
      continue;
    }
    const url = toUrl(rewrite(transpile(text, { jsx: ts.JsxEmit.ReactJSX })));
    localUrls.set(name, url);
    return url;
  }
  throw new Error(`cannot resolve local module ${specifier}`);
}

/** Blank out comments while keeping the real code (used for construct sweeps). */
const stripComments = (text) =>
  text
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .split("\n")
    .map((line) => {
      const at = line.indexOf("//");
      return at === -1 ? line : line.slice(0, at);
    })
    .join("\n");

/* ── Real dependencies and faithful stubs ─────────────────────────────── */

const httpUrl = controllableHttpStubUrl();
const teamopsUrl = moduleUrl("teamops", {
  stubs: { "./http": httpUrl, "./api-envelope": moduleUrl("api-envelope") },
});
const kanbanUrl = createKanbanModuleUrl(httpUrl);
const tasksUrl = moduleUrl("tasks", { stubs: { "./http": httpUrl } });
const progressUrl = toUrl(transpile(read("../../src/lib/teamops-progress.ts")));
const structureUrl = toUrl(
  rewriteLibImports(transpile(read("../../src/lib/swarm-structure-view.ts"))),
);
const timeUrl = toUrl(transpile(read("../../src/lib/time.ts")));
const scalarValueUrl = toUrl(transpile(read("../../src/lib/scalar-value.ts")));

const inboxUrl = toUrl(`
export const fetchRoster = async () => [];
export const registerRosterAgent = async () => {};
export const sendAgentMessage = async () => {};
export const fetchInbox = async () => [];
`);
const serverReasonsUrl = toUrl(`
export const NO_COMPANY_CONFIGURED_VIEW = { title: "", hint: "" };
export function serverReason(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export function isNoCompanyConfigured() { return false; }
`);
const uiUrl = toUrl(`
export const inputCls = "";
export function EmptyState() { return null; }
export function ErrorBox() { return null; }
export function Notice() { return null; }
export function Btn() { return null; }
export function Badge() { return null; }
export function Field() { return null; }
export function SkeletonList() { return null; }
`);
const confirmUrl = toUrl(
  "export function ConfirmDialog() { return null; } export function PendingActionDialog() { return null; }",
);
// The visibility-aware poll is the shared lib helper; the section under test
// imports the REAL module so the timer tests below exercise production code.
const visibilityUrl = moduleUrl("visibility");
const { followVisibility } = await import(visibilityUrl);
const { assertNoPollWhileHiddenAtMount, assertPollPausesAndCatchesUp } = await import(
  new URL("./visibility-poll-harness.mjs", import.meta.url)
);
const patternsUrl = toUrl(`
export function PageHeader() { return null; }
export function PageTabs() { return null; }
export function StateBoundary(props) { return props.children ?? null; }
export function SettingsCard(props) { return props.children ?? null; }
export function SettingsRow(props) { return props.children ?? null; }
export function pageTabIds(baseId, tabId) { return { tab: baseId + "-tab-" + tabId, panel: baseId + "-panel-" + tabId }; }
`);
const sectionTabPanelUrl = toUrl(
  transpile(read("../../src/components/sections/SectionTabPanel.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from "react\/jsx-runtime"/g, `from "${resolve("react/jsx-runtime")}"`)
    .replace(/from "react"/g, `from "${resolve("react")}"`)
    .replace(/from "@\/components\/patterns"/g, `from "${patternsUrl}"`),
);
const sectionTabsUrl = toUrl(
  transpile(read("../../src/components/sections/section-tabs.tsx"), { jsx: ts.JsxEmit.ReactJSX })
    .replace(/from "react\/jsx-runtime"/g, `from "${resolve("react/jsx-runtime")}"`)
    .replace(/from "react"/g, `from "${resolve("react")}"`)
    .replace(/from "@\/components\/patterns"/g, `from "${patternsUrl}"`)
    .replace(/from "\.\/SectionTabPanel"/g, `from "${sectionTabPanelUrl}"`),
);
const sectionHelpersUrl = toUrl(
  transpile(read("../../src/components/sections/section-helpers.ts"))
    .replace(/from "@\/lib\/http"/g, `from "${httpUrl}"`)
    .replace(/from "\.\/section-tabs"/g, `from "${sectionTabsUrl}"`),
);
const mentionUrl = toUrl("export function MentionComposer() { return null; }");
const arenaUrl = toUrl("export function ArenaPanel() { return null; }");
const useNoticeUrl = toUrl(`
export function useNoticeTimer(setNotice) {
  return { flash: (message) => setNotice(message), clear: () => setNotice(null) };
}
`);
const initialLoadUrl = initialLoadStubUrl();
const pendingFeedbackUrl = pendingFeedbackModuleUrl(resolve("react"));

function rewrite(code) {
  for (const [from, to] of [
    ['from "react/jsx-runtime"', `from "${resolve("react/jsx-runtime")}"`],
    ['from "react"', `from "${resolve("react")}"`],
    ['from "lucide-react"', `from "${lucideUrl}"`],
    ['from "@/lib/teamops-progress"', `from "${progressUrl}"`],
    ['from "@/lib/swarm-structure-view"', `from "${structureUrl}"`],
    ['from "@/lib/teamops"', `from "${teamopsUrl}"`],
    ['from "@/lib/kanban"', `from "${kanbanUrl}"`],
    ['from "@/lib/inbox"', `from "${inboxUrl}"`],
    ['from "@/lib/tasks"', `from "${tasksUrl}"`],
    ['from "@/lib/http"', `from "${httpUrl}"`],
    ['from "@/lib/server-reasons"', `from "${serverReasonsUrl}"`],
    ['from "@/lib/time"', `from "${timeUrl}"`],
    ['from "@/lib/scalar-value"', `from "${scalarValueUrl}"`],
    ['from "@/lib/use-notice"', `from "${useNoticeUrl}"`],
    ['from "@/components/hooks/use-initial-load"', `from "${initialLoadUrl}"`],
    ['from "@/components/hooks/use-pending-feedback"', `from "${pendingFeedbackUrl}"`],
    ['from "@/lib/visibility"', `from "${visibilityUrl}"`],
    ['from "@/components/ui"', `from "${uiUrl}"`],
    ['from "@/components/patterns"', `from "${patternsUrl}"`],
    ['from "./SectionTabPanel"', `from "${sectionTabPanelUrl}"`],
    ['from "./section-tabs"', `from "${sectionTabsUrl}"`],
    ['from "./section-helpers"', `from "${sectionHelpersUrl}"`],
    ['from "@/components/primitives/overlays/ConfirmDialog"', `from "${confirmUrl}"`],
    ['from "@/components/groups/MentionComposer"', `from "${mentionUrl}"`],
    ['from "@/components/teamops/arena-panel"', `from "${arenaUrl}"`],
  ]) {
    code = code.replaceAll(from, to);
  }
  return code.replace(
    /from "(@\/components\/teamops\/|\.\/)([^"]+)"/g,
    (_, _prefix, name) => `from "${localUrl(name)}"`,
  );
}
const section = await load(rewrite(transpile(source, { jsx: ts.JsxEmit.ReactJSX })));

/* ── 1. Retention: every read and action survives ─────────────────────── */

// The dispatch lists eight operations; two are pairs (kill/release,
// pause/resume), so there are nine callable names. All nine are pinned.
const OPS_CALLS = [
  "setKillSwitch",
  "pauseBot",
  "resumeBot",
  "handoffTask",
  "matchBots",
  "orgEvents",
];

test("every Team Ops read and action is still imported and called", () => {
  const importBlock = consoleSource.match(/import \{([\s\S]*?)\} from "@\/lib\/teamops";/);
  assert.ok(importBlock, "the section still imports from @/lib/teamops");
  for (const name of OPS_CALLS) {
    assert.match(importBlock[1], new RegExp(`\\b${name}\\b`), `${name} must still be imported`);
    assert.match(consoleSource, new RegExp(`\\b${name}\\(`), `${name} must still be called`);
  }
  assert.match(
    consoleSource,
    /loadReadState\(orgChart,\s*setChartRead\)/,
    "the chart reader is passed to the shared read handler",
  );
  assert.match(
    consoleSource,
    /loadReadState\(fleetHealth,\s*setHealthRead\)/,
    "the fleet health reader is passed to the shared read handler",
  );
  assert.match(
    consoleSource,
    /loadReadState\(killSwitchState,\s*setKillRead\)/,
    "the kill-switch reader is passed to the shared read handler",
  );
});

/* ── 2. No raw JSON <pre> remains ──────────────────────────────────────── */

test("the section renders no raw-JSON <pre> block", () => {
  const code = stripComments(source);
  assert.doesNotMatch(code, /<pre\b/, "a <pre> block is still rendered");
  assert.doesNotMatch(
    code,
    /JSON\.stringify\([^)]*null, 2\)/,
    "pretty-printed JSON is still rendered",
  );
});

/* ── 3. The emergency stop has three distinct states ──────────────────── */

test("the emergency stop renders ENGAGED, OFF and UNKNOWN as different states", () => {
  const engaged = section.killSwitchView({
    active: true,
    detail: "",
    reason: "operator halt",
    paused_count: 3,
  });
  const off = section.killSwitchView({ active: false, detail: "", reason: null, paused_count: 0 });
  const unknown = section.killSwitchView({
    active: null,
    detail: "",
    reason: null,
    paused_count: null,
  });
  const unread = section.killSwitchView(null);

  assert.equal(engaged.label, "ENGAGED");
  assert.equal(off.label, "OFF");
  assert.equal(unknown.label, "UNKNOWN");
  assert.equal(
    new Set([engaged.label, off.label, unknown.label]).size,
    3,
    "the three states must be distinct",
  );
  assert.equal(unread.label, "UNKNOWN", "an unread stop is unknown, never off");
  assert.equal(unread.phase, "unknown");
  assert.match(engaged.note, /operator halt/, "the engaged state shows the reason");
  assert.match(unknown.note, /not off/i);
  assert.doesNotMatch(
    unknown.badge,
    /agent-status-online/,
    "unknown must never wear the healthy badge",
  );
  assert.doesNotMatch(unread.badge, /agent-status-online/);
});

/* ── 4. The four summary tiles, never an unknown as 0 or OFF ──────────── */

test("the summary strip has four tiles and unknown values are never 0 or OFF", () => {
  const unknown = section.teamOpsSummary({
    health: null,
    healthReading: false,
    healthUnavailable: true,
    kill: null,
    killUnavailable: true,
    events: null,
    eventsUnavailable: true,
    bots: null,
  });
  assert.equal(unknown.length, 4);
  const byId = Object.fromEntries(unknown.map((tile) => [tile.id, tile]));
  assert.deepEqual(Object.keys(byId).sort(), ["events", "fleet", "paused", "stop"]);
  assert.equal(byId.stop.value, "UNKNOWN");
  assert.notEqual(byId.stop.value, "OFF");
  assert.equal(byId.fleet.value, "not reported");
  assert.equal(byId.paused.value, "not reported");
  assert.equal(byId.events.value, "not reported");
  for (const tile of unknown) {
    assert.notEqual(tile.value, "0", `${tile.id} must not turn an unknown into a zero`);
  }

  const measured = section.teamOpsSummary({
    health: { summary: { total: 12, healthy: 9 } },
    healthReading: false,
    healthUnavailable: false,
    kill: { active: false, detail: "", reason: null, paused_count: 2 },
    killUnavailable: false,
    events: [{}, {}],
    eventsUnavailable: false,
    bots: [],
  });
  const live = Object.fromEntries(measured.map((tile) => [tile.id, tile]));
  assert.equal(live.stop.value, "OFF");
  assert.equal(live.paused.value, "2");
  assert.equal(live.events.value, "2");
  assert.match(live.fleet.value, /9/);
  assert.match(live.fleet.value, /12/);
});

/* ── 5. Every card keeps a retry path ──────────────────────────────────── */

test("each card's failure or empty state keeps a retry path", () => {
  for (const pin of [
    /onRetry=\{\(\) => void loadKill\(\)\}/,
    /onRetry=\{\(\) => void loadChart\(\)\}/,
    /onRetry=\{\(\) => void loadEvents\(\)\}/,
    /onRetry=\{\(\) =>\s*\{\s*void runMatch\(lastMatchQuery\);\s*\}\}/,
    /onRetry=\{props\.onRetryBots\}/,
  ]) {
    assert.match(consoleSource, pin, `missing retry wiring ${pin}`);
  }
  // The fleet read has no card of its own; the page-level Refresh retries it.
  assert.match(source, /const refreshAll = \(\) => \{/);
  assert.match(source, /setOpsRefresh\(\(count\) => count \+ 1\)/);
});

/* ── 6. Destructive controls go through ConfirmDialog ─────────────────── */

test("pause and both stop transitions are confirmed, never sent directly", () => {
  assert.match(consoleSource, /<PendingActionDialog/);
  assert.doesNotMatch(consoleSource, /window\.confirm/);
  assert.doesNotMatch(
    consoleSource,
    /onClick=\{[^}]*setKillSwitch/,
    "the stop must not be wired straight to a click",
  );
  assert.doesNotMatch(
    consoleSource,
    /onClick=\{[^}]*pauseBot/,
    "pause must not be wired straight to a click",
  );

  const askPause = consoleSource.slice(
    consoleSource.indexOf("const askPause"),
    consoleSource.indexOf("const resume ="),
  );
  assert.match(askPause, /setConfirm\(\{/);
  assert.match(askPause, /await pauseBot\(bot\.name, PAUSE_REASON\)/);

  const askEngage = consoleSource.slice(
    consoleSource.indexOf("const askEngage"),
    consoleSource.indexOf("const askRelease"),
  );
  assert.match(askEngage, /setConfirm\(\{/);
  assert.match(askEngage, /await setKillSwitch\(true, reason\)/);

  const askRelease = consoleSource.slice(
    consoleSource.indexOf("const askRelease"),
    consoleSource.indexOf("const kill = killRead"),
  );
  assert.match(askRelease, /setConfirm\(\{/);
  assert.match(askRelease, /await setKillSwitch\(false, RELEASE_REASON_DEFAULT\)/);
});

/* ── 7. No forbidden construct ─────────────────────────────────────────── */

const FORBIDDEN = [
  [/window\.confirm/, "window.confirm"],
  [/window\.alert/, "window.alert"],
  [/@ts-ignore/, "@ts-ignore"],
  [/@ts-expect-error/, "@ts-expect-error"],
  [/\bas\s+any\b/, "as any"],
  [/\bas\s+unknown\s+as\b/, "as unknown as"],
  [/eslint-disable/, "eslint-disable"],
  [/text-\[10px\]/, "text-[10px]"],
  [/text-\[11px\]/, "text-[11px]"],
  [/\bdebugger\b/, "debugger"],
  [
    /\b(?:bg|text|border|ring|fill|stroke)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b/,
    "raw palette class",
  ],
  [/\w!(?=[.[])/, "non-null assertion"],
  [/\w!\s*[;,)]/, "non-null assertion"],
];

test("the ops console contains no forbidden construct", () => {
  const start = consoleSource.indexOf("/* ═══ Team Ops console");
  // The console module ends at the console: the workbench frame stayed in the
  // section, so the pinned region is the rest of this file.
  const end = consoleSource.length;
  assert.ok(start > 0, "the ops console region marker is missing");
  assert.ok(end > start, "the workbench region marker is missing");
  const ops = consoleSource.slice(start, end);
  for (const [pattern, label] of FORBIDDEN) {
    assert.doesNotMatch(ops, pattern, `the ops console must not use ${label}`);
  }
});

test("the section adds none of the file-wide banned constructs", () => {
  const code = stripComments(`${source}\n${consoleSource}`);
  // `eslint-disable` comments and a non-null assertion predate this change in
  // the workbench half; the ops region is checked strictly above.
  for (const [pattern, label] of FORBIDDEN) {
    if (label === "eslint-disable" || label === "non-null assertion") continue;
    assert.doesNotMatch(code, pattern, `the section must not use ${label}`);
  }
});

/* ── 8. The swarm poll pauses in a hidden tab and catches up on show ────── */

test("the swarm refresh runs every 3 s while visible, none while hidden, and once immediately on show", (t) => {
  assertPollPausesAndCatchesUp(t, { followVisibility, assert });
});

test("a tab hidden at mount starts no swarm interval until it is shown", (t) => {
  assertNoPollWhileHiddenAtMount(t, {
    followVisibility,
    assert,
    hiddenLabel: "a hidden tab must never poll",
  });
});
