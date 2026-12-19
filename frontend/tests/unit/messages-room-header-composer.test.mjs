// messages-room-header-composer.test.mjs - M4 of the Messages workspace redesign.
//
// One room header contract for every conversation kind (group, A→U, A2A
// observe, your direct thread, external), an honest composer in an A2A room you
// only observe, and the composer diet: a four-control core row with the context
// bindings and advanced tools one level down in Attach context / overflow.
//
// The contract and composer rules are pure (components/messages/room-header.ts,
// components/messages/composer.ts), so they are driven for real here by
// transpiling the shipped source; the JSX wiring is pinned from the modules, the
// same contract style the other Messages suites use.
//
// node --test tests/unit/messages-room-header-composer.test.mjs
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
const HEADER = moduleSource("RoomHeader.tsx");
const COMPOSER = moduleSource("MessageComposer.tsx");
const ROOM_HEADER = moduleSource("room-header.ts");
const COMPOSER_RULES = moduleSource("composer.ts");
const HOOK = moduleSource("useMessagesWorkspace.ts");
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
const headerRules = compile(ROOM_HEADER, { "@/lib/messages-view": view });
const composerRules = compile(COMPOSER_RULES, { "./room-header": headerRules });

/* -- fixtures ------------------------------------------------------------- */

const ME = "operator";
const msg = (sender, to) => ({ sender, to });

/* -- 1. one header contract, every kind ----------------------------------- */

test("the room header contract names every conversation kind", () => {
  const { roomHeaderContract } = headerRules;

  const group = roomHeaderContract({
    kind: "group",
    name: "atlas",
    memberCount: 4,
    rosterLine: "4 members",
    presenceLine: "2 of 4 working now",
    me: ME,
  });
  assert.equal(group.title, "# atlas");
  assert.equal(group.badge, "group");
  assert.match(group.meta, /4 members/);
  assert.match(group.meta, /2 of 4 working now/);
  assert.equal(group.mode, "reply");
  assert.equal(group.observeOnly, false);

  // Agent → you: the A→U slice of the direct mailbox.
  const a2u = roomHeaderContract({
    kind: "dm",
    peer: "ada",
    messages: [msg("ada", ME)],
    me: ME,
  });
  assert.equal(a2u.title, "ada");
  assert.equal(a2u.badge, "A→U");
  assert.equal(a2u.meta, "direct");
  assert.equal(a2u.mode, "reply");
  assert.equal(a2u.observeOnly, false);

  // Agent ↔ agent, you observing: both names, the A2A badge, observe.
  const a2a = roomHeaderContract({
    kind: "dm",
    peer: "ada",
    messages: [msg("ada", "bob"), msg("bob", "ada")],
    me: ME,
  });
  assert.equal(a2a.title, "ada ↔ bob");
  assert.equal(a2a.badge, "A2A");
  assert.equal(a2a.meta, "2 agents");
  assert.equal(a2a.mode, "observe");
  assert.equal(a2a.observeOnly, true);

  // Yours → agent: still a direct thread you can reply in.
  const yours = roomHeaderContract({
    kind: "dm",
    peer: "ada",
    messages: [msg(ME, "ada")],
    me: ME,
  });
  assert.equal(yours.title, "ada");
  assert.equal(yours.badge, "direct");
  assert.equal(yours.meta, "direct");
  assert.equal(yours.mode, "reply");

  // External/link threads are not a Messages conversation kind any more:
  // the contract has no external branch (they live in External Phoenix).
  assert.doesNotMatch(ROOM_HEADER, /"external"|kind === "link"|Phoenix Link/);
  assert.doesNotMatch(HEADER, /data-external-untrusted-note/);
});

test("a bound project and company become header context chips", () => {
  const contract = headerRules.roomHeaderContract({
    kind: "group",
    name: "atlas",
    memberCount: 2,
    project: { id: "project-atlas", name: "Atlas" },
    company: { id: "company-acme", name: "Acme" },
    me: ME,
  });
  assert.deepEqual(
    contract.chips.map((chip) => chip.kind),
    ["project", "company"],
  );
  assert.deepEqual(
    contract.chips.map((chip) => chip.name),
    ["Atlas", "Acme"],
  );
});

test("the header renders the contract it was given", () => {
  assert.match(HEADER, /roomHeaderContract\(/);
  assert.match(HEADER, /data-room-badge=\{contract\.kind\}/);
  assert.match(HEADER, /\{contract\.badge\}/);
  assert.match(HEADER, /\{contract\.meta\}/);
  assert.match(HEADER, /\{contract\.mode\}/);
  assert.match(HEADER, /contract\.chips\.map/);
});

test("the open room is named once: the breadcrumb carries ancestors only", () => {
  // The room's own name is the title line. The location line above it is for
  // the rooms that contain it, so the open name is filtered out of the chain
  // (the ancestors read can include it) and the deepest ancestor is the
  // breadcrumb's current step.
  assert.match(
    HEADER,
    /crumbs\.filter\(\(crumb\) => crumb\.name !== openRoomName\)/,
  );
  assert.match(HEADER, /chain=\{ancestorCrumbs\.slice\(0, -1\)\}/);
  assert.match(HEADER, /current=\{ancestorCrumbs\.at\(-1\)\?\.name \?\? ""\}/);
  assert.doesNotMatch(
    HEADER,
    /current=\{sel\.name\}/,
    "the header title already names the open room",
  );
});

/* -- 2. flow honesty in the composer -------------------------------------- */

test("an A2A observer is told they are observing; a participant is not", () => {
  const observing = composerRules.composerState({
    kind: "dm",
    messages: [msg("ada", "bob"), msg("bob", "ada")],
    me: ME,
    title: "ada",
  });
  assert.equal(observing.observeOnly, true);
  assert.equal(observing.notice, "Observe only - sending joins the room");
  assert.equal(observing.placeholder, "Observe only - sending joins the room");

  const participant = composerRules.composerState({
    kind: "dm",
    messages: [msg("ada", ME)],
    me: ME,
    title: "ada",
  });
  assert.equal(participant.observeOnly, false);
  assert.equal(participant.notice, null);
  assert.match(participant.placeholder, /ada/);

  const group = composerRules.composerState({
    kind: "group",
    messages: [],
    me: ME,
    title: "# atlas",
  });
  assert.equal(group.observeOnly, false);
  assert.match(group.placeholder, /group/);

  // The composer renders the state it was given: the notice is a real element
  // and the input reads the same state, so watching cannot look like speaking.
  assert.match(COMPOSER, /data-composer-observe/);
  assert.match(COMPOSER, /composer\.notice/);
  assert.match(COMPOSER, /placeholder=\{composer\.placeholder\}/);
});

/* -- 3. the composer diet ------------------------------------------------ */

test("the default row is exactly message, mention, attach and send", () => {
  assert.deepEqual([...composerRules.COMPOSER_CORE_ROW], [
    "message",
    "mention",
    "attach",
    "send",
  ]);
  const row =
    COMPOSER.split('data-composer-row="core"')[1]?.split("</div>")[0] ?? "";
  const actions = [...row.matchAll(/data-composer-action="([^"]+)"/g)].map(
    (match) => match[1],
  );
  assert.deepEqual(actions, ["message", "mention", "attach", "send"]);
});

test("context bindings and advanced tools are one level down", () => {
  // Attach context owns the project/company bindings and the details rail.
  assert.deepEqual([...composerRules.COMPOSER_ATTACH_ACTIONS], [
    "project",
    "company",
    "details",
  ]);
  // Overflow owns the message type and every room tool the old mode row had.
  assert.deepEqual([...composerRules.COMPOSER_OVERFLOW_ACTIONS], [
    "kind",
    "stream",
    "broadcast",
    "open",
    "escalate",
    "export",
  ]);
  assert.match(COMPOSER, /data-composer-menu="attach"/);
  assert.match(COMPOSER, /data-composer-menu="overflow"/);
  for (const action of composerRules.COMPOSER_ATTACH_ACTIONS) {
    assert.match(
      COMPOSER,
      new RegExp(`data-attach-action="${action}"`),
      `Attach context must offer ${action}`,
    );
  }
  for (const action of composerRules.COMPOSER_OVERFLOW_ACTIONS) {
    assert.match(
      COMPOSER,
      new RegExp(`data-overflow-action="${action}"`),
      `Overflow must offer ${action}`,
    );
  }
  // The project binding is a real action, not decoration.
  assert.match(COMPOSER, /onOpenProjectDetails\?\.\(activeProject\.id\)/);
});

/* -- 4. retention: nothing the header or composer offered is gone -------- */

const RETAINED_COMPOSER_TEXT = [
  "Forward to another group",
  "Target group name",
  "Forwarding…",
  "Existing groups",
  "Replying to",
  "Cancel reply",
  "Tags address",
  "checking with the room…",
  "Room preview failed",
  "room roster",
  "local roster mirror",
  "Broadcast",
  "Escalate",
  "Open",
  "Export",
  "Live",
  "Connecting",
  // The stream-offline label states the truth: no poll refreshes the open
  // transcript, so the composer may not claim one (RTM-5).
  "Offline",
  "Message type",
  "Tag an agent or a role",
  "Mention an agent",
  "Attach context",
  "Send message",
  "More composer tools",
];

const RETAINED_COMPOSER_CONTROLS = [
  "onForward",
  "setForwarding",
  "setForwardRoom",
  "setReplyTo",
  "chooseMention",
  "onComposerKeyDown",
  "setKind",
  "setRoomMode",
  "escalateRoom",
  "setShowDetails",
  "send",
];

const RETAINED_HEADER_TEXT = [
  "Back to chats",
  "Toggle details",
  "Show the",
  "Details",
  "members",
  "Search this conversation",
  "More room actions",
  "Close conversation",
];

const RETAINED_HEADER_CONTROLS = [
  "GroupBreadcrumbs",
  "Avatar",
  "ATTENTION_LABELS",
  "busySummary",
  "membershipHeadline",
  "setShowDetails",
  "setSel(null)",
];

test("every composer and header action survived the diet", () => {
  const composerCode = COMPOSER.replace(/\s+/g, " ");
  for (const text of RETAINED_COMPOSER_TEXT) {
    assert.ok(
      composerCode.includes(text.replace(/\s+/g, " ")),
      `"${text}" must still be offered by the composer`,
    );
  }
  for (const control of RETAINED_COMPOSER_CONTROLS) {
    assert.ok(
      composerCode.includes(control),
      `${control} must still be wired in the composer`,
    );
  }
  const headerCode = HEADER.replace(/\s+/g, " ");
  for (const text of RETAINED_HEADER_TEXT) {
    assert.ok(
      headerCode.includes(text.replace(/\s+/g, " ")),
      `"${text}" must still be offered by the room header`,
    );
  }
  for (const control of RETAINED_HEADER_CONTROLS) {
    assert.ok(
      headerCode.includes(control),
      `${control} must still be wired in the room header`,
    );
  }
  // Actions owned by neighbouring panels stay reachable in the workspace.
  for (const elsewhere of ["Pinned to this room", "Close conversation", "Search chats…"]) {
    assert.ok(
      WORKSPACE.includes(elsewhere),
      `"${elsewhere}" must remain reachable in the workspace`,
    );
  }
});

/* -- 5. house rules ------------------------------------------------------ */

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
  ["RoomHeader.tsx", HEADER],
  ["MessageComposer.tsx", COMPOSER],
  ["room-header.ts", ROOM_HEADER],
  ["composer.ts", COMPOSER_RULES],
  ["useMessagesWorkspace.ts", HOOK],
  ["sections/MessagesSection.tsx", SECTION],
];

test("the header and composer add no suppressed or unsafe construct", () => {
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
