// messages-search-mode.test.mjs - M1 of the Messages workspace redesign.
//
// Search is a MODE, not another filter beside the transcript: while the query
// is non-empty the conversation body is replaced by the grouped results panel,
// selecting a hit opens it and leaves the mode, Escape clears, and a failed
// read is never dressed up as "no match".
//
// The matching/grouping/state rules are pure (components/messages/search.ts),
// so they are driven for real here by transpiling the shipped source; the
// wiring pins read the workspace files, the same contract style the other
// Messages suites use.
//
// node --test tests/unit/messages-search-mode.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("typescript");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const SECTION = read("../../src/components/sections/MessagesSection.tsx");
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";
const WORKSPACE = [SECTION, ...MODULES.map(([, source]) => source)].join("\n");
const SEARCH = moduleSource("search.ts");
const PANEL = moduleSource("SearchResults.tsx");
const HOOK = moduleSource("useMessagesWorkspace.ts");
const LIST = moduleSource("ConversationList.tsx");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");

/* -- the pure search rules, driven from the shipped source ----------------- */

const compiled = ts.transpileModule(SEARCH, {
  compilerOptions: {
    module: ts.ModuleKind.CommonJS,
    target: ts.ScriptTarget.ES2022,
  },
}).outputText;
const moduleShim = { exports: {} };
const requireThatThrows = () => {
  throw new Error("components/messages/search.ts must stay dependency-free");
};
new Function("require", "module", "exports", compiled)(
  requireThatThrows,
  moduleShim,
  moduleShim.exports,
);
const {
  searchWorkspace,
  searchState,
  snippetAround,
  targetIsOpen,
  linkIsUnavailable,
  searchFailureReason,
} = moduleShim.exports;

const message = (id, place, sender, content, target) => ({
  id,
  place,
  sender,
  content,
  at: "2026-12-10T10:00:00.000Z",
  target,
});

const INPUT = {
  messages: [
    message("m1", "# alpha", "ada", "The deploy failed on prod", {
      kind: "group",
      name: "alpha",
    }),
    message("m2", "ada", "ada", "deploy notes for the room", {
      kind: "dm",
      peer: "ada",
    }),
    message("m3", "# beta", "bob", "unrelated chatter", {
      kind: "group",
      name: "beta",
    }),
  ],
  rooms: [
    { id: "group:alpha", name: "alpha", members: ["ada", "bob"] },
    { id: "group:gamma", name: "gamma", members: ["deploy-bot"] },
    { id: "group:beta", name: "beta", members: ["bob"] },
  ],
};

/* -- 1. search is a mode, not a filter beside the body --------------------- */

test("an active query replaces the conversation body with the results panel", () => {
  // One mode switch: query empty -> the normal body; query non-empty -> the
  // results panel. The transcript is only reachable through RoomView, which
  // is the else branch, so it cannot render beside the results.
  assert.match(HOOK, /const query = search\.trim\(\)\.toLowerCase\(\);/);
  assert.match(HOOK, /const searchActive = query\.length > 0;/);
  const flat = SECTION.replace(/\s+/g, " ");
  assert.match(
    flat,
    /detail=\{ searchActive \? \( <SearchResults model=\{model\} \/> \) : sel \? \( <RoomView model=\{model\} \/> \) : null \}/,
    "the detail slot renders exactly one of results / room / nothing",
  );
  // The inbox column is not replaced: it stays the master list.
  assert.match(flat, /list=\{<ConversationList model=\{model\} \/>\}/);
  assert.match(
    SECTION,
    /import \{ SearchResults \} from "@\/components\/messages\/SearchResults";/,
  );
});

/* -- 2. grouped hits, counts from the arrays ------------------------------ */

test("hits are grouped, and each count is the group's own length", () => {
  const hits = searchWorkspace(INPUT, "deploy");
  assert.deepEqual(
    hits.messages.map((m) => m.id),
    ["m1", "m2"],
  );
  assert.deepEqual(
    hits.rooms.map((r) => r.name),
    ["gamma"],
  );
  // The counts ARE the arrays: two messages, one room.
  assert.equal(hits.messages.length, 2);
  assert.equal(hits.rooms.length, 1);
  // A room matches by name too, not just by member.
  assert.deepEqual(
    searchWorkspace(INPUT, "alpha").rooms.map((r) => r.name),
    ["alpha"],
  );
  // An empty query is not a search.
  assert.deepEqual(searchWorkspace(INPUT, "   "), {
    messages: [],
    rooms: [],
  });
  // The panel prints the arrays' lengths rather than a number of its own.
  assert.match(PANEL, /\{searchHits\.messages\.length\}/);
  assert.match(PANEL, /\{searchHits\.rooms\.length\}/);
});

test("a hit carries the matched excerpt, not the whole message", () => {
  const hits = searchWorkspace(INPUT, "deploy");
  assert.match(hits.messages[0].snippet, /deploy/i);
  const long = `${"x".repeat(200)} needle ${"y".repeat(200)}`;
  const snippet = snippetAround(long, "needle", 20);
  assert.match(snippet, /needle/);
  assert.match(snippet, /^…/);
  assert.match(snippet, /…$/);
  assert.ok(snippet.length < long.length);
});

/* -- 3. selecting a hit opens it and exits -------------------------------- */

test("selecting a message or room hit opens it and leaves the mode", () => {
  const messageHandler =
    PANEL.match(/const openMessage = \(hit: MessageHit\) => \{([\s\S]*?)\n  \};/)?.[1] ??
    "";
  assert.match(messageHandler, /requestJump\(target, hit\.id\)/);
  assert.match(messageHandler, /void openRoom\(target\.name\)/);
  assert.match(messageHandler, /openDm\(target\.peer, thread\?\.messages \?\? \[\]\)/);
  assert.match(messageHandler, /openLink\(target\.remote\)/);
  assert.match(messageHandler, /exitSearch\(\);/);

  const roomHandler =
    PANEL.match(/const openRoomHit = \(hit: RoomHit\) => \{([\s\S]*?)\n  \};/)?.[1] ??
    "";
  assert.match(roomHandler, /void openRoom\(hit\.name\)/);
  assert.match(roomHandler, /exitSearch\(\);/);
});

/* -- 4. Escape clears ---------------------------------------------------- */

test("Escape in the search field clears the query and exits", () => {
  assert.match(HOOK, /const exitSearch = \(\) => setSearch\(""\);/);
  assert.match(
    HOOK,
    /if \(e\.key === "Escape" && search\)[\s\S]{0,120}exitSearch\(\);/,
  );
  // Both search fields (the inbox one and the narrow-screen one) share it.
  assert.match(LIST, /onKeyDown=\{onSearchKeyDown\}/);
  assert.match(PANEL, /onKeyDown=\{onSearchKeyDown\}/);
});

/* -- 5. failed search is not "no results" -------------------------------- */

test("a failed search renders the reason and a retry, never the no-match text", () => {
  assert.equal(
    searchState({
      loading: false,
      error: "gateway unreachable",
      messageCount: 0,
      roomCount: 0,
    }),
    "error",
    "an error outranks an empty result set",
  );
  assert.equal(
    searchState({ loading: false, error: null, messageCount: 0, roomCount: 0 }),
    "empty",
  );
  assert.equal(
    searchState({
      loading: true,
      error: "stale",
      messageCount: 3,
      roomCount: 1,
    }),
    "loading",
  );
  assert.equal(
    searchState({ loading: false, error: null, messageCount: 1, roomCount: 0 }),
    "results",
  );

  const errorBranch = PANEL.slice(
    PANEL.indexOf('state === "error"'),
    PANEL.indexOf('state === "empty"'),
  );
  assert.ok(errorBranch.length > 0, "the error branch precedes the empty branch");
  assert.match(errorBranch, /searchError/);
  assert.match(errorBranch, /onRetry=/);
  assert.doesNotMatch(errorBranch, /No room or message matches/);
  assert.match(PANEL, /No room or message matches/);
  // The reason the panel reports is composed from the real read failures.
  assert.match(
    HOOK,
    /const searchError = searchFailureReason\(\{[\s\S]{0,160}linkError,[\s\S]{0,80}error,?\s*\}\)/,
  );
});

/* -- fix rounds: every source failure is surfaced -------------------------- */

test("a real Link read failure is an error, not an empty search", () => {
  // Link is one of the three message sources; a failed read empties it, so
  // the panel must not answer "no match" as if it had been searched.
  const reason = searchFailureReason({
    roomsError: null,
    dmsError: null,
    linkError: "Network error",
    error: null,
  });
  assert.match(reason, /Phoenix Link: Network error/);
  assert.equal(
    searchState({
      loading: false,
      error: reason,
      messageCount: 0,
      roomCount: 0,
    }),
    "error",
  );
  // With hits from the other sources the failure is disclosed above them
  // instead of hiding what was read.
  assert.equal(
    searchState({
      loading: false,
      error: reason,
      messageCount: 2,
      roomCount: 0,
    }),
    "results",
  );
  assert.match(PANEL, /Some sources could not be searched\./);
});

test("a disabled or unconfigured Link is unavailable, not a search failure", () => {
  // The inbox route answers 503 on a default install; that is a feature
  // state, not a failed read, and must not take over the panel.
  const disabled =
    "Phoenix Link is disabled; set [phoenix_link] enabled = true and configure a private key";
  const noKey =
    "Phoenix Link has no private key; POST /api/phoenix-link/identity/init to create one";
  assert.equal(linkIsUnavailable(disabled), true);
  assert.equal(linkIsUnavailable(noKey), true);
  assert.equal(linkIsUnavailable("Network error"), false);

  const reason = searchFailureReason({
    roomsError: null,
    dmsError: null,
    linkError: disabled,
    error: null,
  });
  assert.equal(reason, null, "a disabled feature is not a failed search");
  assert.equal(
    searchState({ loading: false, error: reason, messageCount: 0, roomCount: 0 }),
    "empty",
    "the explicit no-match state is reachable",
  );
  // Instead of an ErrorBox the panel carries one neutral line.
  assert.match(
    HOOK,
    /const linkUnavailable = linkError !== null && linkIsUnavailable\(linkError\);/,
  );
  assert.match(PANEL, /data-search-link-unavailable/);
  assert.match(PANEL, /Phoenix Link is not configured/);
});

test("search failures name the source that failed", () => {
  const reason = searchFailureReason({
    roomsError: "boom",
    dmsError: "bam",
    linkError: "Network error",
    error: "workspace down",
  });
  assert.ok(reason, "a real failure yields a reason");
  assert.match(reason, /Group rooms: boom/);
  assert.match(reason, /A2A threads: bam/);
  assert.match(reason, /Phoenix Link: Network error/);
  assert.match(reason, /Workspace: workspace down/);
});

/* -- fix round: a message hit is reachable --------------------------------- */

test("a message hit carries its id into the open conversation", () => {
  const handler =
    PANEL.match(/const openMessage = \(hit: MessageHit\) => \{([\s\S]*?)\n  \};/)?.[1] ??
    "";
  assert.match(handler, /requestJump\(target, hit\.id\)/);
  assert.match(
    HOOK,
    /const requestJump = \(target: SearchTarget, messageId: string\) => \{[\s\S]{0,200}setRoomSearch\(""\);[\s\S]{0,120}setJumpTarget\(\{ target, messageId \}\);/,
    "a jump clears the in-room filter that could hide the row, then records the target",
  );
  // The request is dropped when the open conversation is no longer its target.
  assert.match(
    HOOK,
    /targetIsOpen\(jumpTarget\.target, sel\)\) setJumpTarget\(null\)/,
  );
});

test("the transcript reveals the target row, highlights it, and discloses a miss", () => {
  assert.match(TRANSCRIPT, /data-message-id=\{m\.id\}/);
  assert.match(
    TRANSCRIPT,
    /row\.scrollIntoView\(\{ behavior: "smooth", block: "center" \}\)/,
  );
  assert.match(TRANSCRIPT, /setFlash\(jumpTarget\.messageId\)/);
  assert.match(TRANSCRIPT, /setJumpMiss\(jumpTarget\.messageId\)/);
  assert.match(TRANSCRIPT, /data-message-jump-miss/);
  assert.match(TRANSCRIPT, /clearJumpTarget\(\);/);
  assert.match(
    TRANSCRIPT,
    /window\.setTimeout\(\(\) => setFlash\(null\), 2600\)/,
    "the highlight is transient",
  );
  // A stale highlight cannot survive a room change.
  assert.match(TRANSCRIPT, /\}, \[openKey\]\);/);
});

test("targetIsOpen accepts only the conversation the hit belongs to", () => {
  assert.equal(
    targetIsOpen(
      { kind: "group", name: "alpha" },
      { kind: "group", name: "alpha" },
    ),
    true,
  );
  assert.equal(
    targetIsOpen(
      { kind: "group", name: "alpha" },
      { kind: "group", name: "beta" },
    ),
    false,
  );
  assert.equal(
    targetIsOpen({ kind: "dm", peer: "ada" }, { kind: "dm", peer: "ada" }),
    true,
  );
  assert.equal(
    targetIsOpen(
      { kind: "link", remote: "npub1" },
      { kind: "link", remote: "npub1" },
    ),
    true,
  );
  assert.equal(targetIsOpen({ kind: "group", name: "alpha" }, null), false);
});

/* -- house rules --------------------------------------------------------- */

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
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s\[]|$)/;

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

const TOUCHED = [
  ["sections/MessagesSection.tsx", SECTION],
  ["messages/search.ts", SEARCH],
  ["messages/SearchResults.tsx", PANEL],
  ["messages/useMessagesWorkspace.ts", HOOK],
  ["messages/ConversationList.tsx", LIST],
  ["messages/RoomTranscript.tsx", TRANSCRIPT],
];

test("the search mode adds no suppressed or unsafe construct", () => {
  for (const [label, source] of TOUCHED) {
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
