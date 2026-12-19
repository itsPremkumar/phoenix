// workforce-section.test.mjs - Phase 3 pilot B: Workforce as master-detail.
//
// The Workforce console was seven tabs stacked into one long scrolling page.
// This suite pins its migration onto the shared page patterns: a `PageHeader`
// and a `MasterDetail` whose list is the searchable queue roster and whose
// detail is the selected queue's existing content. It also pins the RETENTION
// contract - every block title, read and action the old page rendered is still
// there - and the honesty rules: the war-room error branch names the server's
// reason and offers a retry, a failed read never renders as an empty list, and
// no forbidden construct (raw palette, 10px type, suppression, `any` cast,
// non-null assertion, `window.confirm`) appears in the migrated file.
//
// node --test tests/unit/workforce-section.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const WORKFORCE_SRC = read("../../src/components/sections/WorkforceSection.tsx");

/** Blank out comments before class-name and banned-construct scanning. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`, `value!()`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

/**
 * Every banned construct in `source`, by label.
 *
 * Suppressions (`@ts-ignore`, `@ts-expect-error`, `eslint-disable`) only take
 * effect inside comments, so that check reads the RAW source - stripping the
 * comments first would make the assertion unable to ever fail. The class-name
 * and cast checks use the comment-stripped body, because a comment that
 * explains a rule legitimately names the thing it forbids.
 */
function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", RAW_PALETTE.test(body)],
    ["10px type", /text-\[10px\]/.test(body)],
    ["window.confirm", /window\.confirm/.test(body)],
    ["suppressed check", /@ts-ignore|@ts-expect-error|eslint-disable/.test(source)],
    ["any cast", /\bas\s+any\b|\bas\s+unknown\s+as\b/.test(body)],
    ["non-null assertion", NON_NULL_ASSERTION.test(body)],
  ];
  return findings.filter(([, hit]) => hit).map(([label]) => label);
}

/**
 * Evaluate WorkforceSection.tsx with every dependency stubbed. The queue
 * roster, the filter and the row renderer are plain data and React elements,
 * so they can be driven for real without a browser or the Gateway.
 */
function loadWorkforce() {
  const source = ts.transpileModule(WORKFORCE_SRC, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.CommonJS,
      jsx: ts.JsxEmit.ReactJSX,
      esModuleInterop: true,
    },
  }).outputText;

  const React = require("react");
  // `__esModule` keeps TypeScript's interop from enumerating the proxy's own
  // keys (it has none); every icon name then resolves to an inert component.
  const lucide = new Proxy(
    { __esModule: true },
    { get: (target, key) => (key in target ? target[key] : () => null) },
  );
  const primitives = {
    SearchField: (props) =>
      React.createElement("input", {
        "aria-label": props["aria-label"],
        value: props.value,
        onChange: (event) => props.onChange(event.target.value),
      }),
  };

  const module = { exports: {} };
  const stubRequire = (id) => {
    if (id === "react") return React;
    if (id === "react/jsx-runtime") return require("react/jsx-runtime");
    if (id === "lucide-react") return lucide;
    if (id === "@/components/primitives") return primitives;
    return {};
  };
  new Function("exports", "module", "require", source)(module.exports, module, stubRequire);
  return module.exports;
}

/* ── Page shell ─────────────────────────────────────────────────────────── */

test("the page is built from the shared PageHeader and PageTabs patterns", () => {
  const importStatement =
    WORKFORCE_SRC.match(/import\s*\{[^}]*\}\s*from\s*"@\/components\/patterns"/s)?.[0] ?? "";
  assert.match(importStatement, /\bPageHeader\b/, "PageHeader comes from @/components/patterns");
  assert.match(importStatement, /\bPageTabs\b/, "PageTabs comes from @/components/patterns");
  assert.match(WORKFORCE_SRC, /<PageHeader[\s\S]*?title="Workforce"/, "the page opens with the Workforce header");
  assert.match(
    WORKFORCE_SRC,
    /<PageHeader[\s\S]*?<PageTabs[\s\S]*?aria-label="Workforce queues"/,
    "the seven queues are the header's tab strip",
  );
  assert.match(WORKFORCE_SRC, /role="tabpanel"/, "the selected queue is rendered as a tabpanel");
  assert.match(
    WORKFORCE_SRC,
    /role="tabpanel" aria-label=\{selectedQueue\.label\}/,
    "the tabpanel is labelled by the tab that owns it",
  );
});

/* ── Retention: nothing the old page rendered may disappear ─────────────── */

// Extracted from the pre-migration file, one entry per rendered block. Dynamic
// titles are pinned by their static prefix.
const RETAINED_BLOCK_TITLES = [
  // The seven queues.
  "War Room",
  "Bot Inbox",
  "Presence",
  "Curator",
  "Automation",
  "Oversight",
  "Insights",
  // War room panels, in their original order.
  "Human Approval Queue",
  "Autonomous Standup Briefing",
  "Token Burn-Rate & Financial Governance",
  "Task Contracts & Definition of Done",
  "Living Specification:",
  "Active Workforce Presence",
  "Resource Locks (Concurrency Control)",
  "Canary Staging Watchdog & Automated Gate",
  "Workspace Checkpoints & Warm Resume",
  "SWE-Bench Evaluation Arena & Fleet Leaderboard",
  "Visual QA & Headless Browser Evidence",
  "AVO Lineage Preview",
  "Epistemic Belief Graph & Bayesian Calibration",
  "RSI Preview",
  "Deterministic Trajectory Replayer & Time-Travel Debugger",
  "Self-Configuration Preview",
  "Agent Meta-Compiler Preview",
  "Perpetual Daemon Preview",
  "Flight Recorder (Event Stream)",
  // The other queues' panels.
  "Send bot DM",
  "Inbox —",
  "Project presence",
  "Project state",
  "Skill curator",
  "Skill usage",
  "Schedule blueprints",
  "Eval suites",
  "Pending approvals",
  "Council cases",
  "Week digest",
  "Autonomy advice",
  "Local endpoint",
];

test("every original block title survives the migration", () => {
  // Scan code, not comments: a title quoted in a comment explaining its
  // removal would otherwise satisfy the pin.
  const code = stripComments(WORKFORCE_SRC);
  for (const title of RETAINED_BLOCK_TITLES) {
    assert.ok(code.includes(title), `the "${title}" block must still be rendered`);
  }
});

// Every read/action the section imported and wired. A migration may move a
// panel, never drop the call behind it.
const RETAINED_READS = [
  "fetchInbox",
  "sendDM",
  "ackDM",
  "listProjects",
  "fetchPresence",
  "fetchProjectState",
  "fetchCuratorReport",
  "fetchSkillUsage",
  "runCurator",
  "fetchBlueprints",
  "launchBlueprint",
  "fetchBenchmarkSuites",
  "runBenchmarkSuite",
  "listCouncilCases",
  "fetchPendingApprovals",
  "decideApproval",
  "fetchConsoleInsights",
  "fetchOpsAdvice",
  "localEndpointHealth",
  "fetchWarRoomData",
  "resolveApprovalRequest",
  "createCheckpoint",
  "restoreCheckpoint",
  "probeCanary",
  "registerEpistemicClaim",
  "triggerRSICycle",
  "replayTrajectory",
  "fetchSelfConfigStatus",
  "inferSelfConfig",
  "tuneSelfConfig",
  "fetchMetaLineage",
  "compileNextGenBlueprint",
  "benchmarkBlueprint",
  "fetchPerpetualStatus",
  "startPerpetualDaemon",
  "stopPerpetualDaemon",
  "triggerPerpetualHeartbeat",
  "triggerPerpetualDiscovery",
  "triggerPerpetualConsolidation",
  "createPerpetualGoal",
  "reportedList",
];

test("every original read and action is still wired", () => {
  const code = stripComments(WORKFORCE_SRC);
  for (const name of RETAINED_READS) {
    assert.ok(code.includes(name), `the ${name} call must survive the migration`);
  }
});

/* ── States ─────────────────────────────────────────────────────────────── */

test("the war-room read names the reason, offers a retry, and never renders the empty state", () => {
  const start = WORKFORCE_SRC.indexOf("error={warRoom.error}");
  assert.ok(start > 0, "the war-room error is handed to its boundary");
  const end = WORKFORCE_SRC.indexOf("warRoom.data ?", start);
  assert.ok(end > start, "the war-room branch order must be error before data");
  const boundary = WORKFORCE_SRC.slice(WORKFORCE_SRC.lastIndexOf("<StateBoundary", start), end);
  assert.match(boundary, /error=\{warRoom\.error\}/, "the reason and a retry");
  assert.match(boundary, /onRetry=\{warRoom\.reload\}/, "the failure is retryable");
  assert.doesNotMatch(boundary, /EmptyState/, "a failed read is never the empty state");
  assert.doesNotMatch(boundary, /empty=/, "the war-room boundary has no empty state to fall through to");
});

/* ── Queue set ──────────────────────────────────────────────────────────── */

test("the queue set is explicit, complete, and drives the tab strip", () => {
  const { QUEUES } = loadWorkforce();
  assert.deepEqual(
    QUEUES.map((queue) => queue.id),
    ["warroom", "inbox", "presence", "curator", "automation", "oversight", "insights"],
    "all seven queues, in the old tab order",
  );
  for (const queue of QUEUES) {
    assert.ok(queue.label.length > 0, `${queue.id} has a tab label`);
    assert.ok(queue.hint.length > 0, `${queue.id} keeps its hint`);
  }
  const body = stripComments(WORKFORCE_SRC);
  assert.match(body, /items=\{queues\.map\(\(queue\) => \(\{ id: queue\.id, label: queue\.label \}\)\)\}/, "the strip renders the filtered roster");
  assert.match(body, /value=\{selected\}/, "the strip reflects the selected queue");
  assert.match(body, /const selectedQueue = queues\.find\(\(queue\) => queue\.id === selected\) \?\? null/, "the panel is the selected queue");
});

test("search filters the queue roster by label and hint", () => {
  const { filterQueues } = loadWorkforce();
  const roster = [
    { id: "warroom", label: "War Room", hint: "Approvals and telemetry" },
    { id: "inbox", label: "Bot Inbox", hint: "Direct messages" },
    { id: "presence", label: "Presence", hint: "Project roster" },
  ];
  assert.deepEqual(filterQueues(roster, "inbox").map((queue) => queue.id), ["inbox"]);
  assert.deepEqual(filterQueues(roster, "  DIRECT  ").map((queue) => queue.id), ["inbox"], "hint match, trimmed and case-insensitive");
  assert.deepEqual(filterQueues(roster, "zzz"), [], "no match is an explicit empty result");
  assert.deepEqual(filterQueues(roster, ""), roster, "a blank query keeps every queue");
  assert.match(stripComments(WORKFORCE_SRC), /No queue matches “\{query\}”\. Try “war room”, “inbox”, “skills”, or clear the search\./, "an empty result is stated, never a blank pane");
});

test("both project pickers disclose a failed list, retry it, and never keep a stale roster", () => {
  const body = stripComments(WORKFORCE_SRC);
  assert.doesNotMatch(body, /\.catch\(\(\) => \{\}\)/, "a failed project read must not be swallowed");
  const warRoom = body.slice(body.indexOf("function WarRoomTab"), body.indexOf("function QueueDetail"));
  assert.match(warRoom, /const \[projectsError, setProjectsError\] = useState<string \| null>\(null\)/);
  assert.match(warRoom, /setProjectsError\(errMsg\(e\)\)/, "the server's reason is kept");
  assert.match(
    warRoom,
    /setProjects\(p\.map\(\(x\) => \(\{ id: x\.id, name: x\.name \}\)\)\)/,
    "the list is always published, including an empty answer",
  );
  assert.match(warRoom, /setSelectedProject\(""\)/, "an empty list clears the selection");
  assert.match(warRoom, /onRetry=\{\(\) => setProjectsNonce/, "the failure is retryable");
  assert.match(
    warRoom,
    /projectsError \? "Projects could not be listed" : "No projects exist yet"/,
    "a failed read is not worded as an empty install",
  );
  // Both project-list effects re-run on the page-level Refresh.
  assert.equal(
    (body.match(/\[props\.focusedProjectId, props\.refreshToken, projectsNonce\]/g) || []).length,
    2,
    "presence and war room both refresh their project list",
  );
});

/* ── Forbidden constructs ───────────────────────────────────────────────── */

test("the migrated file uses semantic tokens and no suppressed or unsafe construct", () => {
  assert.deepEqual(forbiddenFindings(WORKFORCE_SRC), []);
});

test("the forbidden-construct scan detects each construct it forbids", () => {
  // Proves the scan bites instead of matching nothing: in particular, the
  // suppression probe is a real comment, which is the only place a
  // `@ts-ignore` can work - so this test fails if the scan ever goes back to
  // reading the stripped source.
  const probes = {
    "raw palette class": '<div className="bg-rose-500" />',
    "10px type": '<span className="text-[10px]" />',
    "window.confirm": 'window.confirm("go?")',
    "suppressed check": "// @ts-ignore\nconst value = 1;",
    "any cast": "const value = payload as any;",
    "non-null assertion": "const name = bot!.name; const run = value!();",
  };
  for (const [label, probe] of Object.entries(probes)) {
    assert.ok(forbiddenFindings(probe).includes(label), `the scan must detect ${label}`);
  }
  assert.deepEqual(forbiddenFindings("const value = 1;"), [], "a clean source has no findings");
});
