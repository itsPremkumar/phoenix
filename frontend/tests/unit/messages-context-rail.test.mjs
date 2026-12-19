// messages-context-rail.test.mjs - M2 of the Messages workspace redesign.
//
// One context rail with five tabs replaces the old details pane. This suite
// pins the ARIA tab contract (order, ids, roving tab stop, arrow/Home/End), the
// retention list (every block the old pane rendered has a tab home), the
// honesty rule (a failed read is an error with its reason + Retry, never the
// empty state), and the responsive shape (column at lg+, sheet below it).
//
// The tab vocabulary and the read-state rule are pure
// (components/messages/context-rail.ts), so they are driven for real here by
// transpiling the shipped source; the JSX wiring is pinned from the modules,
// the same contract style the other Messages suites use.
//
// node --test tests/unit/messages-context-rail.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";
const WORKSPACE = [
  read("../../src/components/sections/MessagesSection.tsx"),
  ...MODULES.map(([, source]) => source),
].join("\n");

const RAIL_RULES = moduleSource("context-rail.ts");
const RAIL = moduleSource("ContextRail.tsx");
const MEMBERS = moduleSource("MembersPanel.tsx");
const ACTIVITY = moduleSource("ActivityPanel.tsx");
const POLLS = moduleSource("PollsPanel.tsx");
const FILES = moduleSource("FilesPanel.tsx");
const DETAILS = moduleSource("DetailsPane.tsx");
const HOOK = moduleSource("useMessagesWorkspace.ts");
const ROOM_VIEW = moduleSource("RoomView.tsx");
const COMPOSER = moduleSource("MessageComposer.tsx");

const NEW_OR_MODIFIED = [
  ["context-rail.ts", RAIL_RULES],
  ["ContextRail.tsx", RAIL],
  ["MembersPanel.tsx", MEMBERS],
  ["ActivityPanel.tsx", ACTIVITY],
  ["PollsPanel.tsx", POLLS],
  ["FilesPanel.tsx", FILES],
  ["DetailsPane.tsx", DETAILS],
  ["RoomView.tsx", ROOM_VIEW],
  ["MessageComposer.tsx", COMPOSER],
  ["useMessagesWorkspace.ts", HOOK],
];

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
 * Suppressions only take effect inside comments, so that probe reads the RAW
 * source; the class-name and cast checks read the comment-stripped body
 * because a comment may legitimately name the thing it forbids.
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

/* -- the pure tab rules, driven from the shipped source -------------------- */

const compiled = ts.transpileModule(RAIL_RULES, {
  compilerOptions: {
    module: ts.ModuleKind.CommonJS,
    target: ts.ScriptTarget.ES2022,
  },
}).outputText;
const moduleShim = { exports: {} };
const requireThatThrows = () => {
  throw new Error("components/messages/context-rail.ts must stay dependency-free");
};
new Function("require", "module", "exports", compiled)(
  requireThatThrows,
  moduleShim,
  moduleShim.exports,
);
const {
  CONTEXT_RAIL_TABS,
  contextPanelId,
  contextTabId,
  nextTabIndex,
  railReadState,
} = moduleShim.exports;

test("the rail has exactly five tabs in the locked order", () => {
  assert.deepEqual(
    CONTEXT_RAIL_TABS.map((tab) => tab.id),
    ["members", "activity", "polls", "files", "details"],
  );
  assert.deepEqual(
    CONTEXT_RAIL_TABS.map((tab) => tab.label),
    ["Members", "Activity", "Polls", "Files", "Details"],
  );
});

test("tab and panel ids are one stable pair per tab", () => {
  for (const tab of CONTEXT_RAIL_TABS) {
    assert.equal(contextTabId(tab.id), `messages-context-tab-${tab.id}`);
    assert.equal(contextPanelId(tab.id), `messages-context-panel-${tab.id}`);
    assert.notEqual(contextTabId(tab.id), contextPanelId(tab.id));
  }
});

test("arrow keys wrap and Home/End jump to the ends", () => {
  assert.equal(nextTabIndex(0, "ArrowRight", 5), 1);
  assert.equal(nextTabIndex(4, "ArrowRight", 5), 0, "ArrowRight wraps");
  assert.equal(nextTabIndex(0, "ArrowLeft", 5), 4, "ArrowLeft wraps");
  assert.equal(nextTabIndex(2, "Home", 5), 0);
  assert.equal(nextTabIndex(2, "End", 5), 4);
  assert.equal(nextTabIndex(-1, "ArrowRight", 5), 1);
  assert.equal(
    nextTabIndex(2, "ArrowDown", 5),
    null,
    "a horizontal strip leaves vertical arrows to the page",
  );
  assert.equal(nextTabIndex(2, "Enter", 5), null);
  assert.equal(nextTabIndex(0, "ArrowRight", 0), null);
});

test("a failed read is an error, never an empty state", () => {
  assert.equal(
    railReadState({ error: "gateway answered 500", loading: false, count: 0 }),
    "error",
  );
  assert.equal(
    railReadState({ error: "gateway answered 500", loading: false, count: 4 }),
    "error",
  );
  assert.equal(
    railReadState({ error: null, loading: true, count: 0 }),
    "loading",
  );
  assert.equal(
    railReadState({ error: null, loading: false, count: 0 }),
    "empty",
  );
  assert.equal(
    railReadState({ error: null, loading: false, count: 2 }),
    "ready",
  );
});

/* -- 1. the ARIA tab contract ---------------------------------------------- */

test("the tablist is a real horizontal ARIA tablist with roving tab stops", () => {
  assert.match(RAIL, /role="tablist"/);
  assert.match(RAIL, /aria-orientation="horizontal"/);
  assert.match(RAIL, /aria-label="Room context"/);
  assert.match(RAIL, /onKeyDown=\{onTabKeyDown\}/);
  assert.match(RAIL, /role="tab"/);
  assert.match(RAIL, /id=\{contextTabId\(tab\.id\)\}/);
  assert.match(RAIL, /aria-controls=\{contextPanelId\(tab\.id\)\}/);
  assert.match(RAIL, /aria-selected=\{selected\}/);
  assert.match(RAIL, /tabIndex=\{index === rovingIndex \? 0 : -1\}/);
  assert.match(
    RAIL,
    /nextTabIndex\(selectedIndex, event\.key, CONTEXT_RAIL_TABS\.length\)/,
  );
});

test("every tab owns a labelled panel and only one is exposed at a time", () => {
  assert.match(RAIL, /role="tabpanel"/);
  assert.match(RAIL, /id=\{contextPanelId\(props\.id\)\}/);
  assert.match(RAIL, /aria-labelledby=\{contextTabId\(props\.id\)\}/);
  assert.match(RAIL, /hidden=\{props\.activeTab !== props\.id\}/);
  // A panel with no focusable content is itself the tab stop; one with
  // controls must not be, or Tab lands on the panel before its controls.
  assert.match(RAIL, /tabIndex=\{props\.focusable \? undefined : 0\}/);
  for (const name of [
    "MembersPanel",
    "ActivityPanel",
    "PollsPanel",
    "FilesPanel",
    "DetailsPane",
  ]) {
    assert.match(RAIL, new RegExp(`<${name}\\b`), name);
  }
});

/* -- 2. retention: the old details pane lives on, under tabs -------------- */

const RETAINED_BLOCK_TITLES = [
  "Members in this group",
  "INHERITED (",
  "RULE MATCHED (",
  "EXCLUDED (",
  "EXPIRED (",
  "Include again",
  "Add a bot…",
  "Room icon:",
  "Groups inside this one",
  "Add a group inside",
  "Supervise the team",
  "Start a run…",
  "Settle a disagreement",
  "Ask the council…",
  "Post as group decision",
  "Recent team events",
  "Delete group",
  "Membership could not be read",
  "Group roster unavailable",
  "Room runs unavailable",
  "Team events unavailable",
  "Decisions made (",
  "Needs attention (",
  "No groups inside this one yet",
  // The poll block moved out of the composer into the rail.
  "No polls yet",
  "Polls could not be read",
  "Close poll",
  "Ask the room…",
  "Option A, Option B, Option C",
  // The rail's own destructive action.
  "Close conversation",
];

test("every block the old details pane rendered still has a tab home", () => {
  const code = stripComments(WORKSPACE).replace(/\s+/g, " ");
  for (const title of RETAINED_BLOCK_TITLES) {
    assert.ok(code.includes(title), `the "${title}" block must still be rendered`);
  }
});

const RETAINED_READS = [
  "listRoomRuns",
  "startRoomRun",
  "cancelRoomRun",
  "deleteRoom",
  "setMemberExcluded",
  "addRoomMember",
  "removeRoomMember",
  "roomRoster",
  "roomActivity",
  "listRoomPolls",
  "createRoomPoll",
  "voteRoomPoll",
  "closeRoomPoll",
  "runCouncil",
  "postToRoom",
  "updateGroupProfile",
  "orgEvents",
  "GroupProfilePanel",
  "GroupActivityPanel",
  "SubgroupList",
  "MemberRow",
];

test("every read the old pane wired is still called", () => {
  const code = stripComments(WORKSPACE);
  for (const name of RETAINED_READS) {
    assert.ok(code.includes(name), `the ${name} call must survive the rail`);
  }
});

/* -- 3. per-tab reads: failure is never empty ------------------------------ */

test("every read-bearing tab says why it failed and offers Retry", () => {
  const cases = [
    ["MembersPanel.tsx", MEMBERS, /Group roster unavailable/],
    ["ActivityPanel.tsx", ACTIVITY, /Room runs unavailable/],
    ["PollsPanel.tsx", POLLS, /Polls could not be read/],
    ["DetailsPane.tsx", DETAILS, /Team events unavailable/],
  ];
  for (const [label, source, reason] of cases) {
    assert.match(source, reason, label);
    assert.match(source, /<ErrorBox/, `${label} renders the reason in an ErrorBox`);
    assert.match(source, /onRetry=\{/, `${label} offers Retry`);
  }
});

test("a failed read never renders as that tab's empty state", () => {
  for (const [label, source] of [
    ["MembersPanel.tsx", MEMBERS],
    ["ActivityPanel.tsx", ACTIVITY],
    ["PollsPanel.tsx", POLLS],
    ["DetailsPane.tsx", DETAILS],
  ]) {
    const errorAt = source.indexOf('=== "error"');
    assert.ok(errorAt > -1, `${label} branches on the shared error state`);
    const loadingAt = source.indexOf('=== "loading"', errorAt);
    assert.ok(loadingAt > errorAt, `${label} orders error before loading`);
    const branch = source.slice(errorAt, loadingAt);
    assert.match(branch, /<ErrorBox/, label);
    assert.doesNotMatch(branch, /<EmptyState/, label);
  }
});

/* -- 4. responsive shape --------------------------------------------------- */

test("the rail is a column at lg+ and a Sheet below it", () => {
  assert.match(
    RAIL,
    /import \{ Sheet \} from "@\/components\/primitives\/overlays\/Sheet";/,
  );
  assert.match(RAIL, /if \(!railWide\) \{/);
  assert.match(RAIL, /<Sheet[\s\S]*?onClose=\{onClose\}/);
  assert.match(RAIL, /<aside[\s\S]*?aria-label="Conversation details"/);
  assert.match(RAIL, /max-lg:inset-0/);
});

test("the rail's open state is remembered per room, with no new persistence", () => {
  assert.match(
    HOOK,
    /const \[railOpenByRoom, setRailOpenByRoom\] = useState<Record<string, boolean>>\(\{\}\);/,
  );
  assert.match(HOOK, /const railRoomKey = sel/);
  assert.match(HOOK, /railOpenByRoom\[railRoomKey\] \?\? railWide/);
  assert.match(HOOK, /window\.matchMedia\("\(min-width: 1024px\)"\)/);
  assert.doesNotMatch(HOOK, /localStorage|sessionStorage/);
});

/* -- 5. the tab contents --------------------------------------------------- */

test("the files tab is honest about having no room file client, and links out", () => {
  assert.match(FILES, /No room files/);
  assert.match(FILES, /workspaceViewUrlFor\("files"\)/);
  assert.match(FILES, /<EmptyState/);
});

test("the members list states an unreported presence once, not per row", () => {
  // A row repeats only what the server said. The list owns the absence, with
  // a count and the reason, instead of eleven rows each reading "state not
  // reported".
  assert.doesNotMatch(stripComments(MEMBERS), /"state not reported"/);
  assert.match(
    MEMBERS,
    /entry\.state \? entry\.detail \|\| resolvePresence\(entry\.state\)\.label : ""/,
  );
  assert.match(MEMBERS, /unreportedState > 0/);
  assert.match(MEMBERS, /\{unreportedState\} of\{" "\}/);
  // A row with nothing to say renders no trailing text at all.
  assert.match(moduleSource("MemberRow.tsx"), /props\.detail \?/);
});

test("the poll list, its votes and its creation form live in the rail", () => {
  assert.match(POLLS, /createRoomPoll\(/);
  assert.match(POLLS, /voteRoomPoll\(/);
  assert.match(POLLS, /closeRoomPoll\(/);
  assert.match(POLLS, /New poll/);
  assert.doesNotMatch(COMPOSER, /createRoomPoll\(/);
  assert.doesNotMatch(COMPOSER, /voteRoomPoll\(/);
});

test("details renders room metadata as labelled rows, not raw JSON", () => {
  for (const label of ['"Room id"', '"Kind"', '"Created"', '"Project"', '"Company"']) {
    assert.ok(DETAILS.includes(label), `details names ${label}`);
  }
  assert.match(DETAILS, /<DetailRow/);
});

test("details keeps the destructive actions, including Leave", () => {
  assert.match(DETAILS, /Close conversation/);
  assert.match(DETAILS, /<ConfirmDialog/);
});

/* -- 6. house rules -------------------------------------------------------- */

test("the rail renders no raw JSON <pre>", () => {
  for (const [label, source] of NEW_OR_MODIFIED) {
    assert.doesNotMatch(stripComments(source), /<pre[\s>]/, label);
  }
});

test("the new modules use semantic tokens and no suppressed or unsafe construct", () => {
  for (const [label, source] of NEW_OR_MODIFIED) {
    assert.deepEqual(forbiddenFindings(source), [], label);
  }
});

test("the forbidden-construct scan detects each construct it forbids", () => {
  const probes = {
    "raw palette class": '<div className="bg-rose-500" />',
    "10px type": '<span className="text-[10px]" />',
    "window.confirm": 'window.confirm("go?")',
    "suppressed check": "// @ts-ignore\nconst value = 1;",
    "any cast": "const value = payload as any;",
    "non-null assertion": "const name = bot!.name; const run = value!();",
  };
  for (const [label, probe] of Object.entries(probes)) {
    assert.ok(
      forbiddenFindings(probe).includes(label),
      `the scan must detect ${label}`,
    );
  }
  assert.deepEqual(forbiddenFindings("const value = 1;"), []);
});
