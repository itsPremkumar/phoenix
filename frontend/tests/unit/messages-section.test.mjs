// messages-section.test.mjs - Phase 3 pilot C: Messages as master-detail.
//
// MessagesSection was a three-column surface (conversation list, open room,
// details pane) with its own hand-rolled header. This suite pins the migration
// onto the shared page patterns: a `PageHeader` and a `MasterDetail` whose list
// is the searchable conversation list and whose detail is the open room's
// existing content (header, roster, transcript, activity, polls, composer).
//
// It also pins the RETENTION contract - every block title and read the old
// section rendered is still there - and the honesty rules: a failed room read
// names the server's reason and offers a retry, it never renders as an empty
// room; the `?room=` deep link still resolves; the selected row carries
// `aria-current`; and no forbidden construct (raw palette, 10px type,
// `window.confirm`, suppression, `any` cast, non-null assertion) appears.
//
// node --test tests/unit/messages-section.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

// The Messages workspace is a shell plus its panel modules; these pins span
// them, so they read the whole workspace rather than any one file.
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MESSAGES_SRC = [
  read("../../src/components/sections/MessagesSection.tsx"),
  ...readdirSync(MESSAGES_DIR)
    .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
    .sort()
    .map((file) => readFileSync(new URL(file, MESSAGES_DIR), "utf8")),
].join("\n");
// The deep-link chain is split across three files; the test reads the two it
// does not own to prove the whole path still lines up.
const CHAT_VIEW_SRC = [
  read("../../src/components/ChatView.tsx"),
  // The deep-link resolution moved into the navigation hook with the split.
  read("../../src/components/chat/use-navigation-wiring.ts"),
].join("\n");
const WORKSPACE_VIEW_SRC = read("../../src/lib/workspace-view.ts");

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

/* ── Page shell ─────────────────────────────────────────────────────────── */

test("the page is built from the shared PageHeader and MasterDetail patterns", () => {
  const importStatement =
    MESSAGES_SRC.match(/import\s*\{[^}]*\}\s*from\s*"@\/components\/patterns"/s)?.[0] ?? "";
  assert.match(importStatement, /\bPageHeader\b/, "PageHeader comes from @/components/patterns");
  assert.match(importStatement, /\bMasterDetail\b/, "MasterDetail comes from @/components/patterns");
  assert.match(MESSAGES_SRC, /<PageHeader[\s\S]*?title="Messages"/, "the page opens with the Messages header");
  assert.match(MESSAGES_SRC, /<MasterDetail[\s\S]*?listLabel="Conversations"/, "the master list is labelled");
  assert.match(MESSAGES_SRC, /empty=\{(?!\s*\})/, "the empty slot is supplied, not left blank");
});

/* ── Retention: nothing the old section rendered may disappear ──────────── */

// Extracted from the pre-migration file, one entry per rendered block. Dynamic
// titles are pinned by their static prefix.
const RETAINED_BLOCK_TITLES = [
  // List header and its controls.
  "Search chats…",
  "Message an agent directly…",
  "A2A chats live inside a conversation",
  "New group",
  "Add group inside",
  "Start from a template",
  "Members (comma-separated bot names)",
  "Create group",
  "Working now",
  // The chips and the disclosures beside them.
  'direct: "A2A"',
  'a2u: "A→U"',
  "data-messages-hidden-summary",
  "data-messages-unsearched",
  "data-messages-a2u-note",
  // The per-list failure states.
  "Group list unavailable",
  "A2A threads unavailable",
  "Agent roster unavailable",
  "Conversations couldn't be loaded",
  "Group structure unavailable",
  // The open room header.
  "Pick a conversation",
  "Back to chats",
  "Toggle details",
  // The details pane.
  "Members in this group",
  "Room icon:",
  "INHERITED (",
  "RULE MATCHED (",
  "EXCLUDED (",
  "EXPIRED (",
  "Decisions made (",
  "Needs attention (",
  "Groups inside this one",
  "Supervise the team",
  "Start a run…",
  "Settle a disagreement",
  "Ask the council…",
  "Post as group decision",
  "Recent team events",
  "Delete group",
  "Include again",
  "Add a bot…",
  "Membership could not be read",
  "Group roster unavailable",
  "Room runs unavailable",
  "Team events unavailable",
  // The transcript and its states.
  "No messages yet",
  "Could not read this room",
  "This is a fetch failure, not an empty room",
  "History not read yet — open the room",
  "This message was deleted.",
  "Approve",
  "Reject",
  "Accept",
  "Decline",
  "pinned",
  "edited",
  // The footer: polls, room modes, composer.
  "Polls",
  "Broadcast",
  "Export",
  "Escalate",
  "No polls yet",
  "Polls could not be read",
  "Replying to",
  "Forward to another group",
  "Tags address",
  "Tag an agent or a role",
  "Write a message",
  // The filtered-away and unreadable states.
  "No chats yet",
  "Nothing matches this filter",
  "Clear filter and search",
  "No bots are working right now",
  "Nothing shown as working",
];

test("every original block title survives the migration", () => {
  // Scan code, not comments: a title quoted in a comment explaining its
  // removal would otherwise satisfy the pin. JSX text is free to wrap across
  // lines, so whitespace is collapsed before matching a title.
  const code = stripComments(MESSAGES_SRC).replace(/\s+/g, " ");
  for (const title of RETAINED_BLOCK_TITLES) {
    assert.ok(code.includes(title), `the "${title}" block must still be rendered`);
  }
});

// External linking lives only in the External Phoenix view. Messages is
// local-only: no link card, chip, rows, identity/contacts loads or send path.
test("Messages carries no external-linking surface", () => {
  assert.doesNotMatch(MESSAGES_SRC, /phoenix-link|PhoenixLink|Phoenix Link/);
  assert.doesNotMatch(MESSAGES_SRC, /data-external|onOpenExternal|openLink/);
  assert.doesNotMatch(MESSAGES_SRC, /external: "External"/);
  assert.doesNotMatch(MESSAGES_SRC, /kind: "link"/);
  assert.doesNotMatch(MESSAGES_SRC, /Open External Phoenix/);
});

// Every read/action the section imported and wired. A migration may move a
// block, never drop the call behind it.
const RETAINED_READS = [
  "listRooms",
  "getRoom",
  "createRoom",
  "postToRoom",
  "deleteRoom",
  "startRoomRun",
  "listRoomRuns",
  "cancelRoomRun",
  "listDmThreads",
  "ensureRosterAgent",
  "unreadCount",
  "markSeen",
  "subscribeRoomEvents",
  "setRoomTyping",
  "listRoomPolls",
  "createRoomPoll",
  "voteRoomPoll",
  "closeRoomPoll",
  "setRoomMode",
  "listRoomTemplates",
  "createRoomFromTemplate",
  "markRoomMessageRead",
  "escalateRoom",
  "addRoomMember",
  "removeRoomMember",
  "listRoomMembers",
  "editRoomMessage",
  "deleteRoomMessage",
  "reactToRoomMessage",
  "forwardRoomMessage",
  "groupTree",
  "roomRoster",
  "roomBreadcrumbs",
  "createSubgroup",
  "moveGroup",
  "mergeGroups",
  "setMemberExcluded",
  "roomActivity",
  "createPluginCard",
  "updatePluginCard",
  "listCompanies",
  "createCompanyGroup",
  "listProjects",
  "updateGroupProfile",
  "fetchRoster",
  "sendAgentMessage",
  "fetchBots",
  "runCouncil",
  "orgEvents",
];

test("every original read and action is still wired", () => {
  const code = stripComments(MESSAGES_SRC);
  for (const name of RETAINED_READS) {
    assert.ok(code.includes(name), `the ${name} call must survive the migration`);
  }
});

/* ── States ─────────────────────────────────────────────────────────────── */

test("the room error branch names the reason, offers a retry, and never renders the empty state", () => {
  const start = MESSAGES_SRC.indexOf('roomRead?.state === "failed"');
  const end = MESSAGES_SRC.indexOf('roomRead?.state === "loading"', start);
  assert.ok(start > 0 && end > start, "the failed branch must come before the loading branch");
  const branch = MESSAGES_SRC.slice(start, end);
  assert.match(branch, /roomReadError/, "the server's reason is rendered");
  assert.match(branch, /onRetry=\{/, "the failure is retryable");
  assert.doesNotMatch(branch, /EmptyState/, "a failed read is never the empty state");
  assert.doesNotMatch(branch, /No messages yet/, "a failed read is never a quiet room");
});

/* ── Deep links ─────────────────────────────────────────────────────────── */

test("the room query parameter path still resolves a room", () => {
  // `?room=` survives navigation because the messages view declares it…
  assert.match(
    WORKSPACE_VIEW_SRC,
    /messages:\s*\["room"\]/,
    "the messages view keeps the room parameter",
  );
  // …the shell resolves it into the one-shot open request…
  assert.match(CHAT_VIEW_SRC, /params\.get\("room"\)/);
  assert.match(CHAT_VIEW_SRC, /openRoomDetail\(room\)/);
  // …and the section opens that room through its own openRoom.
  assert.match(
    MESSAGES_SRC,
    /const openRoomRequest = props\.openRoomRequest;[\s\S]{0,200}void openRoom\(openRoomRequest\.name\)/,
    "the request opens the named room",
  );
});

/* ── Selection + search ─────────────────────────────────────────────────── */

test("the selected room row is marked aria-current by id, not by index", () => {
  assert.match(
    MESSAGES_SRC,
    /aria-current=\{isActive \? "true" : undefined\}/,
    "the current row is announced",
  );
  assert.match(
    MESSAGES_SRC,
    /const isActive =\s*activeConvId !== null && c\.id === activeConvId;/,
    "selection is an id comparison",
  );
  assert.doesNotMatch(
    MESSAGES_SRC,
    /isActive\s*=\s*[^;]*index/,
    "a row position is not a selection",
  );
});

test("search filters the room list", () => {
  assert.match(MESSAGES_SRC, /onChange=\{\(e\) => setSearch\(e\.target\.value\)\}/);
  assert.match(MESSAGES_SRC, /const query = search\.trim\(\)\.toLowerCase\(\);/);
  assert.match(
    MESSAGES_SRC,
    /const convs = allConvs\.filter\(\(c\) => matchesFilter\(c, filter, query\)\);/,
    "the rows render from the filtered list",
  );
  // The rendered sections consume `convs`, never the unfiltered `allConvs`.
  assert.match(MESSAGES_SRC, /sectionConversations\(\s*convs,/);
});

/* ── Forbidden constructs ───────────────────────────────────────────────── */

test("the details overlay owns the whole detail slot on narrow screens", () => {
  // MasterDetail hides the conversation list below `lg` whenever a detail is
  // open, so the overlay's containing block is the full-width detail slot. An
  // offset left over from the old three-column layout would leave the chat
  // visible and interactive beside a pane that covers only the right part.
  const aside =
    MESSAGES_SRC.match(/<aside[\s\S]*?aria-label="Conversation details"/)?.[0] ?? "";
  assert.ok(aside, "the details pane is still an aside");
  assert.match(aside, /max-lg:inset-0/, "the overlay is anchored to all four edges");
  assert.doesNotMatch(
    aside,
    /md:max-lg:left-80/,
    "no viewport-based offset beside a list that MasterDetail already hides",
  );
});

test("the migrated file uses semantic tokens and no suppressed or unsafe construct", () => {
  assert.deepEqual(forbiddenFindings(MESSAGES_SRC), []);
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
