// messages-inbox-attention.test.mjs - M3 of the Messages workspace redesign.
//
// One inbox with two chip rows (scope, filter) and attention-ordered sections.
// The rules that decide what a chip shows, which section a row lands in and
// which attention kind a row carries are pure
// (components/messages/inbox.ts), so they are driven for real here by
// transpiling the shipped source; the JSX wiring is pinned from the modules,
// the same contract style the other Messages suites use.
//
// node --test tests/unit/messages-inbox-attention.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const SECTION = read("../../src/components/sections/MessagesSection.tsx");
const MESSAGES_VIEW = read("../../src/lib/messages-view.ts");
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";
const INBOX = moduleSource("inbox.ts");
const LIST = moduleSource("ConversationList.tsx");
const HEADER = moduleSource("RoomHeader.tsx");
// The list/inbox model moved to use-room-list.ts; these pins follow it.
const HOOK = moduleSource("use-room-list.ts");
const TYPES = moduleSource("types.ts");
const WORKSPACE = [SECTION, ...MODULES.map(([, source]) => source)].join("\n");

/* -- load the shipped pure modules ---------------------------------------- */

/**
 * Transpile one TS module to CommonJS and evaluate it with a require that only
 * resolves the modules it is allowed to depend on. A dependency the module
 * should not have throws, so an accidental import is a test failure rather
 * than a second implementation drifting beside this one.
 */
function compile(source, dependencies) {
  const compiled = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
    },
  }).outputText;
  const shim = { exports: {} };
  const requireThatResolves = (name) => {
    const dependency = dependencies[name];
    if (dependency) return dependency;
    throw new Error(`${name} must not be imported by this module`);
  };
  new Function("require", "module", "exports", compiled)(
    requireThatResolves,
    shim,
    shim.exports,
  );
  return shim.exports;
}

const view = compile(MESSAGES_VIEW, {});
const {
  matchesScope,
  matchesInboxFilter,
  attentionOf,
  attentionRank,
  inboxSections,
  orderedSections,
  sectionIsOpen,
  sectionHeadingId,
  sectionBodyId,
  inboxEmptyState,
  withoutGroupRows,
  INBOX_SCOPES,
  INBOX_FILTERS,
  INBOX_CHIPS,
  chipLabel,
  ATTENTION_ORDER,
} = compile(INBOX, { "@/lib/messages-view": view });

/* -- fixtures ------------------------------------------------------------- */

const ME = "operator";

const item = (over = {}) => ({
  id: "dm:ada",
  kind: "dm",
  origin: "local",
  messages: [],
  unread: 0,
  projectId: null,
  companyId: null,
  scopeState: null,
  activity: null,
  presence: null,
  ...over,
});

const ids = (rows) => rows.map((row) => row.id);

const msg = (over = {}) => ({
  kind: "message",
  sender: "ada",
  to: ME,
  read: true,
  deleted: false,
  ...over,
});

/* -- 1. scope and filter keep only their family --------------------------- */

const INBOX_ROWS = [
  item({ id: "group:alpha", kind: "group" }),
  item({
    id: "group:atlas",
    kind: "group",
    projectId: "project-atlas",
    companyId: "company-atlas",
  }),
  item({ id: "group:beacon", kind: "group", projectId: "project-beacon" }),
  item({ id: "dm:ada" }),
  item({ id: "group:old", kind: "group", scopeState: "archived" }),
];

test("each scope keeps only its family", () => {
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "all"))), [
    "group:alpha",
    "group:atlas",
    "group:beacon",
    "dm:ada",
  ]);
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "groups"))), [
    "group:alpha",
    "group:atlas",
    "group:beacon",
  ]);
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "direct"))), [
    "dm:ada",
  ]);
  // A company-owned room is the Companies scope; a plain project room is
  // Projects. One room is never listed under both chip presses.
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "projects"))), [
    "group:beacon",
  ]);
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "companies"))), [
    "group:atlas",
  ]);
  assert.deepEqual(ids(INBOX_ROWS.filter((row) => matchesScope(row, "archived"))), [
    "group:old",
  ]);
  // Archived mail is in the archive, not the live inbox, so it is not counted
  // twice by All.
  assert.equal(
    ids(INBOX_ROWS.filter((row) => matchesScope(row, "all"))).includes("group:old"),
    false,
  );
});

test("each filter keeps only its slice", () => {
  const agentToAgent = item({
    id: "dm:a-b",
    messages: [msg({ sender: "ada", to: "bob" })],
  });
  const agentToUser = item({
    id: "dm:a-u",
    messages: [msg({ sender: "ada", to: ME })],
  });
  const userToAgent = item({
    id: "dm:u-a",
    messages: [msg({ sender: ME, to: "ada" })],
  });
  const group = item({ id: "group:g", kind: "group" });
  // Local rows only: external/link threads no longer exist in Messages, so
  // no row carries an origin and none is counted here.
  const rows = [agentToAgent, agentToUser, userToAgent, group];

  // A2A is every direct thread: agent<->agent AND agent->user.
  assert.deepEqual(ids(rows.filter((row) => matchesInboxFilter(row, "a2a", ME))), [
    "dm:a-b",
    "dm:a-u",
    "dm:u-a",
  ]);
  // A->U is the same mailbox narrowed to mail an agent addressed to the user.
  assert.deepEqual(ids(rows.filter((row) => matchesInboxFilter(row, "a2u", ME))), [
    "dm:a-u",
  ]);
  // Unread only counts a measured positive count; Needs you is the attention
  // family, and All keeps everything.
  assert.deepEqual(
    ids(
      [item({ id: "dm:1", unread: 2 }), item({ id: "dm:2", unread: 0 }), item({ id: "dm:3", unread: null })].filter(
        (row) => matchesInboxFilter(row, "unread", ME),
      ),
    ),
    ["dm:1"],
  );
  assert.equal(matchesInboxFilter(item({ id: "x" }), "all", ME), true);
  assert.equal(
    matchesInboxFilter(
      item({ messages: [msg({ kind: "question" })] }),
      "needs-you",
      ME,
    ),
    true,
  );
  assert.equal(matchesInboxFilter(item({ id: "y" }), "needs-you", ME), false);
});

test("the chip vocabulary is the six scopes and the five filters, in order", () => {
  assert.deepEqual([...INBOX_SCOPES], [
    "all",
    "groups",
    "direct",
    "projects",
    "companies",
    "archived",
  ]);
  assert.deepEqual([...INBOX_FILTERS], [
    "needs-you",
    "unread",
    "a2a",
    "a2u",
    "all",
  ]);
});

test("the chip registry declares every chip once and exactly one shared All", () => {
  const ids = INBOX_CHIPS.map((chip) => chip.id);
  assert.equal(new Set(ids).size, ids.length, "no chip is declared twice");
  // The one All is shared by both facets: the two-row bar used to carry two.
  const shared = INBOX_CHIPS.filter((chip) => chip.shared);
  assert.deepEqual(
    shared.map((chip) => chip.id),
    ["all"],
    "exactly one chip resets both facets",
  );
  assert.equal(shared[0].facet, "scope");
  // The scope segment IS the scope list, in the same order.
  assert.deepEqual(
    INBOX_CHIPS.filter((chip) => chip.facet === "scope").map((chip) => chip.id),
    [...INBOX_SCOPES],
  );
  // Every chip has copy and is either a scope or a focus - never neither.
  for (const chip of INBOX_CHIPS) {
    assert.ok(chip.facet === "scope" || chip.facet === "focus");
    assert.ok(chipLabel(chip).length > 0, `${chip.id} has no label`);
  }
});

/* -- 2. one attention model, in priority order ---------------------------- */

test("attention order is approval > input > failure > running > unread", () => {
  assert.deepEqual([...ATTENTION_ORDER], [
    "approval",
    "input",
    "failure",
    "running",
    "unread",
  ]);
  const approval = msg({ kind: "approval_request" });
  const input = msg({ kind: "question" });
  const failure = msg({ kind: "blocker" });

  // Every signal at once resolves to the highest one.
  const everything = item({
    messages: [failure, input, approval],
    presence: ["busy"],
    unread: 3,
  });
  assert.equal(attentionOf(everything, ME), "approval");
  assert.equal(
    attentionOf(item({ messages: [failure, input], presence: ["busy"], unread: 3 }), ME),
    "input",
  );
  assert.equal(
    attentionOf(item({ messages: [failure], presence: ["busy"], unread: 3 }), ME),
    "failure",
  );
  assert.equal(attentionOf(item({ presence: ["busy"], unread: 3 }), ME), "running");
  assert.equal(attentionOf(item({ unread: 3 }), ME), "unread");

  // Measured room activity is the same signal class as presence.
  assert.equal(attentionOf(item({ activity: ["crashed"] }), ME), "failure");
  assert.equal(attentionOf(item({ activity: ["working"] }), ME), "running");

  // Only the LAST live message asks something of you: an answered question
  // followed by an ordinary note is not still a question.
  assert.equal(
    attentionOf(item({ messages: [input, msg({ kind: "message" })] }), ME),
    null,
  );
  // Your own message is not a request addressed to you.
  assert.equal(
    attentionOf(item({ messages: [msg({ sender: ME, to: "ada", kind: "question" })] }), ME),
    null,
  );
  // A deleted row is not the conversation's last word.
  assert.equal(
    attentionOf(item({ messages: [input, msg({ kind: "message", deleted: true })] }), ME),
    "input",
  );

  // The rank function orders by the same list.
  assert.ok(attentionRank("approval") < attentionRank("input"));
  assert.ok(attentionRank("input") < attentionRank("failure"));
  assert.ok(attentionRank("failure") < attentionRank("running"));
  assert.ok(attentionRank("running") < attentionRank("unread"));
  assert.ok(attentionRank("unread") < attentionRank(null));
});

test("an unread count the server did not report stays null, never 0", () => {
  // null is "not reported": it is not evidence of unread...
  assert.equal(attentionOf(item({ unread: null }), ME), null);
  // ...and it is not evidence of read either: only a measured count matches.
  assert.equal(matchesInboxFilter(item({ unread: null }), "unread", ME), false);
  assert.equal(attentionOf(item({ unread: 0 }), ME), null);
  assert.equal(attentionOf(item({ unread: 1 }), ME), "unread");
  // The inbox row keeps the distinction instead of flattening it to a number.
  assert.match(HOOK, /unreadReported/);
  assert.match(TYPES, /unreadReported\?: boolean/);
});

test("sections are attention-ordered and a count is the array's own length", () => {
  const sections = inboxSections(
    [
      item({ id: "dm:plain" }),
      item({ id: "dm:unread", unread: 2 }),
      item({ id: "dm:question", messages: [msg({ kind: "question" })] }),
      item({ id: "group:room", kind: "group" }),
      item({ id: "group:project", kind: "group", projectId: "p1" }),
      item({ id: "group:company", kind: "group", companyId: "co1" }),
      item({
        id: "group:atlas",
        kind: "group",
        projectId: "p2",
        companyId: "co2",
      }),
    ],
    ME,
  );
  const byKey = Object.fromEntries(sections.map((section) => [section.key, section]));
  for (const key of ["needs-you", "unread", "direct", "group-rooms"]) {
    assert.equal(byKey[key]?.rows.length, 1, `${key} holds its one row`);
  }
  // The company binding wins the filing, so Companies is reachable for the
  // realistic row that carries both ids, and Projects keeps the plain one.
  assert.deepEqual(ids(byKey.projects?.rows ?? []), ["group:project"]);
  assert.deepEqual(ids(byKey.companies?.rows ?? []), [
    "group:company",
    "group:atlas",
  ]);
  // The displayed order is the attention order, and empty sections render
  // nothing at all.
  const ordered = orderedSections(sections);
  assert.deepEqual(
    ordered.map((section) => section.key),
    [
      "needs-you",
      "unread",
      "direct",
      "group-rooms",
      "projects",
      "companies",
    ],
  );
  for (const section of ordered) assert.ok(section.rows.length > 0);
});

test("an empty filter names its scope and offers the next action", () => {
  // Every filter has its own sentence; a shared "no results" would not say
  // which lens produced the emptiness.
  const cases = [
    ["all", "unread", /No unread conversations in All/],
    ["direct", "a2u", /No agent mail addressed to you in A2A/],
    ["groups", "direct", /No direct threads in Groups/],
    ["projects", "needs-you", /Nothing needs you in Projects/],
    ["companies", "all", /No conversations in Companies/],
  ];
  for (const [scope, filter, pattern] of cases) {
    const state = inboxEmptyState(scope, filter);
    assert.match(state.title, pattern);
    assert.ok(state.actionLabel.length > 0, "an empty state offers an action");
    assert.ok(state.hint.length > 0, "an empty state explains itself");
  }
  // The action leads somewhere different from where the reader is stuck.
  const unread = inboxEmptyState("all", "unread");
  assert.equal(unread.nextFilter, "all");
  const a2u = inboxEmptyState("all", "a2u");
  assert.equal(a2u.nextFilter, "direct");
  const emptyArchive = inboxEmptyState("archived", "all");
  assert.equal(emptyArchive.nextScope, "all");
  // "No chats yet" stays the honest empty-inbox state, not a filter state.
  assert.match(inboxEmptyState("all", "all").title, /No conversations|No chats yet/);
});

/* -- 3. A2A starts folded, and its disclosure expands it ------------------ */

test("A2A is collapsed by default and the disclosure expands it", () => {
  const agentToAgent = item({
    id: "dm:a-b",
    messages: [msg({ sender: "ada", to: "bob" })],
  });
  const section = inboxSections([agentToAgent], ME).find(
    (candidate) => candidate.key === "agent-conversations",
  );
  assert.ok(section, "an agent<->agent thread is the A2A section");
  assert.equal(section.collapsible, true);
  assert.equal(section.defaultOpen, false);
  // A real count: the section's own rows.
  assert.equal(section.rows.length, 1);
  assert.equal(sectionIsOpen(section, {}), false);
  assert.equal(sectionIsOpen(section, { "agent-conversations": true }), true);
  // A section that is not the A2A slice has nothing to fold.
  const direct = inboxSections([item({ id: "dm:ada" })], ME).find(
    (candidate) => candidate.key === "direct",
  );
  assert.equal(direct.defaultOpen, true);
  assert.equal(direct.collapsible, false);

  // The column wires the disclosure for real: aria-expanded, the shared
  // open rule, and a toggle that the keyboard reaches because it is a button.
  assert.match(LIST, /sectionIsOpen\(section, folded\)/);
  assert.match(LIST, /aria-expanded=\{sectionIsOpen\(section, folded\)\}/);
  assert.match(LIST, /aria-controls=\{sectionBodyId\(section\.key\)\}/);
  assert.match(LIST, /<button[\s\S]{0,400}onClick=\{\(\) => setFolded/);
  assert.equal(sectionHeadingId("agent-conversations"), "messages-inbox-agent-conversations-heading");
  assert.equal(sectionBodyId("agent-conversations"), "messages-inbox-agent-conversations-rows");
});

/* -- fix round 1: lens, summary and company reachability ------------------ */

test("a groups lens never hides the non-group sections, and is scoped", () => {
  const mixed = inboxSections(
    [
      item({ id: "group:room", kind: "group" }),
      item({ id: "dm:ada" }),
      item({ id: "dm:unread", unread: 2 }),
    ],
    ME,
  );
  // While a lens re-lists the groups, the DM trays stay in the column.
  const remaining = orderedSections(withoutGroupRows(mixed));
  assert.deepEqual(remaining.map((section) => section.key), ["unread", "direct"]);
  assert.deepEqual(
    ids(remaining.flatMap((section) => section.rows)),
    ["dm:unread", "dm:ada"],
  );
  // Every lens reads the scoped rows: a Direct scope must not leave the
  // Working tab listing groups the scope hid.
  assert.match(LIST, /renderWorkingTab\(scopedGroupRows\)/);
  assert.match(LIST, /scopedGroupRows\.map\(renderConvRow\)/);
  assert.doesNotMatch(LIST, /renderWorkingTab\(groupRows\)/);
  assert.doesNotMatch(LIST, /groupRows\.map\(renderConvRow\)/);
  // The lens is rendered beside the remaining sections, not instead of them.
  assert.match(
    LIST,
    /\{orderedSections\(\s*groupsTab === "all"\s*\?\s*inboxBuckets\s*:\s*withoutGroupRows\(inboxBuckets\),\s*\)\.map\(/,
  );
});

test("the hidden summary agrees with the visible body", () => {
  // The body renders `scopedConvs`, so the printed count is measured against
  // it; the filter's intermediate count is named separately.
  assert.match(
    LIST,
    /const hidden = hiddenSummary\(convs\.length, allConvs\.length\);/,
  );
  assert.match(
    LIST,
    /const scopedHidden = hiddenSummary\(\s*scopedConvs\.length,\s*allConvs\.length,\s*\);/,
  );
  assert.match(LIST, /\{scopedHidden \?\? hidden\}/);
  assert.match(LIST, /left by the filter, before the scope/);
});

test("a company-owned room is reachable under Companies, not only Projects", () => {
  const room = item({
    id: "group:atlas",
    kind: "group",
    projectId: "p1",
    companyId: "c1",
  });
  assert.equal(matchesScope(room, "companies"), true);
  assert.equal(matchesScope(room, "projects"), false);
  const companies = inboxSections([room], ME).find(
    (section) => section.key === "companies",
  );
  assert.ok(companies, "the Companies section holds the room");
  assert.deepEqual(ids(companies.rows), ["group:atlas"]);
});

/* -- 4. retention: nothing the old list offered is gone ------------------- */

const RETAINED_LIST_TEXT = [
  "Search chats…",
  "Message an agent directly…",
  "New group",
  "Add group inside",
  "Start from a template",
  "Members (comma-separated bot names)",
  "Create group",
  "Working now",
  "data-messages-hidden-summary",
  "data-messages-unsearched",
  "data-messages-a2u-note",
  "Group list unavailable",
  "A2A threads unavailable",
  "Agent roster unavailable",
  "Conversations couldn't be loaded",
  "Group structure unavailable",
  "No chats yet",
  "Nothing matches this filter",
  "Clear filter and search",
  "No bots are working right now",
  "Nothing shown as working",
  'direct: "A2A"',
  'a2u: "A→U"',
];

const RETAINED_LIST_CONTROLS = [
  "openRoom(",
  "openDm(",
  "startDm",
  "setSearch",
  "setFilter",
  "setGroupsTab",
  "setCollapsed",
  "setNewDm",
  "setShowNewGroup",
  "setCreateTemplate",
  "setNewGroupCompany",
  "setNewGroupProject",
  "setNewGroupParent",
  "setMergingRoom",
  "setSubgroupFor",
  "renderGroupControls",
  "renderGroupTabs",
  "renderWorkingTab",
  "renderConvRow",
  "GroupTreeSidebar",
  "NewSubgroupForm",
];

test("every room, thread and control the list had before is still reachable", () => {
  const code = WORKSPACE.replace(/\s+/g, " ");
  for (const text of RETAINED_LIST_TEXT) {
    assert.ok(code.includes(text.replace(/\s+/g, " ")), `"${text}" must still be offered`);
  }
  for (const control of RETAINED_LIST_CONTROLS) {
    assert.ok(code.includes(control), `${control} must still be wired`);
  }
  // The two chips the workspace vocabulary owns keep their exact words, in
  // the one label map both the filter bar and the list header read.
  assert.match(INBOX, /direct: "A2A"/);
  assert.match(INBOX, /a2u: "A→U"/);
  // The open conversation's header still offers its controls.
  assert.match(HEADER, /Back to chats/);
  assert.match(HEADER, /Toggle details/);
});

test("the row, the header and the badge read one attention model", () => {
  // The model is derived once in the hook...
  assert.match(HOOK, /attentionOf\(/);
  assert.match(HOOK, /const attentionByConv = useMemo\(/);
  assert.match(HOOK, /const activeAttention =/);
  // ...and the row reads it instead of classifying again.
  assert.match(LIST, /attentionByConv\[c\.id\]/);
  assert.doesNotMatch(LIST, /attentionOf\(/);
  // ...and so does the open room's header.
  assert.match(HEADER, /activeAttention/);
  assert.match(HEADER, /ATTENTION_LABELS\[activeAttention\]/);
  assert.doesNotMatch(HEADER, /attentionOf\(/);
});

/* -- 5. house rules ------------------------------------------------------- */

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

const NEW_OR_MODIFIED = [
  ["inbox.ts", INBOX],
  ["ConversationList.tsx", LIST],
  ["RoomHeader.tsx", HEADER],
  ["useMessagesWorkspace.ts", HOOK],
  ["types.ts", TYPES],
  ["sections/MessagesSection.tsx", SECTION],
];

test("the new inbox adds no suppressed or unsafe construct", () => {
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
