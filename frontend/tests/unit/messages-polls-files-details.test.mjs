// messages-polls-files-details.test.mjs - M5 of the Messages workspace redesign.
//
// Polls become first-class cards (in the transcript timeline and in the Polls
// tab), creation becomes a real sheet with validation, the Files tab stays
// honest about what this build can and cannot read, and Details keeps every
// row and action while turning the bound project/company into real links.
//
// The card arithmetic, the timeline merge, the draft validation and the
// exactly-once vote guard are pure (components/messages/poll-card.ts and
// poll-actions.ts), so they are driven for real here by transpiling the shipped
// source with an injected stub transport. The JSX wiring is pinned from the
// modules, the same contract style the other Messages suites use.
//
// node --test tests/unit/messages-polls-files-details.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const _read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";

const POLL_RULES = moduleSource("poll-card.ts");
const POLL_ACTIONS = moduleSource("poll-actions.ts");
const POLL_CARD = moduleSource("PollCard.tsx");
const POLL_COMPOSER = moduleSource("PollComposer.tsx");
const POLLS = moduleSource("PollsPanel.tsx");
const FILES = moduleSource("FilesPanel.tsx");
const DETAILS = moduleSource("DetailsPane.tsx");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");
// The workspace hook and the poll hook it composes: the poll state and its
// actions moved to use-room-polls.ts, so the pins read the pair.
const HOOK = ["useMessagesWorkspace.ts", "use-room-polls.ts"]
  .map(moduleSource)
  .join("\n");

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

const pollRules = compile(POLL_RULES, {});
const pollActionsModule = compile(POLL_ACTIONS, {});

/* -- fixtures ------------------------------------------------------------- */

const OPERATOR = "operator";
const fixturePoll = {
  id: "poll_1",
  room: "atlas",
  question: "Which board should we ship first?",
  options: ["Atlas board", "Beacon board"],
  votes: { ada: 0, bob: 1, cy: 1, operator: 1 },
  created_by: "ada",
  created_at: "2026-12-10T10:05:00Z",
  closed: false,
};

const occurrences = (source, pattern) =>
  (source.match(pattern) ?? []).length;

/* -- 1. the poll card ----------------------------------------------------- */

test("a poll renders as a card with question, options, bars, percentages, votes and status", () => {
  const { pollCardView, pollPercent, pollYourVote } = pollRules;
  const view = pollCardView(fixturePoll, OPERATOR);

  assert.equal(view.status, "open");
  assert.equal(view.open, true);
  assert.equal(view.total, 4, "four distinct voters");
  assert.deepEqual(
    view.rows.map((row) => [row.label, row.count, row.percent, row.mine]),
    [
      ["Atlas board", 1, 25, false],
      ["Beacon board", 3, 75, true],
    ],
    "counts, rounded percentages and the operator's own vote",
  );
  assert.equal(pollPercent(1, 3), 33);
  assert.equal(pollPercent(2, 3), 67);
  assert.equal(pollPercent(5, 0), 0, "no votes is 0%, not a division by zero");
  assert.equal(pollYourVote(fixturePoll, "nobody"), null);
  assert.equal(
    pollYourVote({ options: ["a", "b"], votes: { operator: 9 } }, OPERATOR),
    null,
    "a stored choice outside the options is not claimed as a vote",
  );

  // The card renders the view it computed, never its own arithmetic.
  assert.match(POLL_CARD, /pollCardView\(/);
  assert.match(POLL_CARD, /data-poll-status=\{view\.status\}/);
  assert.match(POLL_CARD, /data-poll-bar/);
  assert.match(POLL_CARD, /style=\{\{ width: `\$\{row\.percent\}%` \}\}/);
  assert.match(POLL_CARD, /data-poll-count=\{row\.count\}/);
  assert.match(POLL_CARD, /data-poll-percent=\{row\.percent\}/);
  assert.match(POLL_CARD, /\{view\.total\} vote/);
  assert.match(POLL_CARD, /\{props\.poll\.question\}/);
});

test("a closed poll shows results read-only, with no vote and no close action", () => {
  const { pollCardView } = pollRules;
  const view = pollCardView({ ...fixturePoll, closed: true }, OPERATOR);
  assert.equal(view.status, "closed");
  assert.equal(view.open, false);
  assert.equal(view.rows.length, 2, "the results stay visible");

  // Exactly one vote control exists in the source, inside the open branch;
  // the closed branch renders the same rows as static results.
  assert.equal(occurrences(POLL_CARD, /data-poll-vote/g), 1);
  assert.match(POLL_CARD, /view\.open \?/);
  assert.match(POLL_CARD, /data-poll-result=\{row\.index\}/);
  assert.match(POLL_CARD, /view\.open && \(/);
  assert.match(POLL_CARD, /Closed - results only/);
});

test("a failed poll read or action shows its reason inline, never a blank card", () => {
  // Per-card action failure is local state, so one poll's error cannot blank
  // the list around it.
  assert.match(POLL_CARD, /const \[error, setError\] = useState/);
  assert.match(POLL_CARD, /role="alert"/);
  assert.match(POLL_CARD, /\{error\}/);
  // A poll reporting no options says so instead of rendering an empty card.
  assert.match(POLL_CARD, /no options/);
  // The list read failure is named in the transcript with a Retry.
  assert.match(TRANSCRIPT, /Polls could not be read/);
  assert.match(TRANSCRIPT, /onRetry=\{[\s\S]{0,120}loadPolls/);
});

test("poll cards are placed in the transcript by their own timestamp", () => {
  const { interleavePollRuns } = pollRules;
  const messages = [
    { id: "m1", at: "2026-12-10T10:00:00Z" },
    { id: "m2", at: "2026-12-10T10:10:00Z" },
    { id: "m3", at: "2026-12-10T10:20:00Z" },
  ];
  const polls = [
    { id: "p2", created_at: "2026-12-10T10:15:00Z" },
    { id: "p1", created_at: "2026-12-10T10:05:00Z" },
    { id: "p0", created_at: "2026-12-10T09:00:00Z" },
    { id: "p3", created_at: "2026-12-10T11:00:00Z" },
  ];
  const timeline = interleavePollRuns(messages, polls, (rows) =>
    rows.map((message) => message.id),
  );
  assert.deepEqual(
    timeline.map((item) =>
      item.kind === "poll" ? `poll:${item.poll.id}` : `run:${item.run}`,
    ),
    [
      "poll:p0",
      "run:m1",
      "poll:p1",
      "run:m2",
      "poll:p2",
      "run:m3",
      "poll:p3",
    ],
    "a poll sits before the first message newer than it; an old poll leads and a new one trails",
  );
  // The transcript consumes the merge instead of re-sorting messages itself.
  assert.match(TRANSCRIPT, /interleavePollRuns\(/);
  assert.match(TRANSCRIPT, /<PollCard/);
});

/* -- 2. one vote path ----------------------------------------------------- */

test("the card and the tab vote through the same client exactly once", async () => {
  const { createPollActions } = pollActionsModule;
  const calls = [];
  const actions = createPollActions({
    vote: async (room, pollId, choice, voter) => {
      calls.push({ room, pollId, choice, voter });
      return {
        id: pollId,
        room,
        question: "Q",
        options: ["a", "b"],
        votes: { [voter]: choice },
        created_by: voter,
        created_at: "2026-12-10T10:00:00Z",
        closed: false,
      };
    },
    close: async () => null,
  });

  // A double click (or the card plus the tab acting at once) is one call.
  const [first, second] = await Promise.all([
    actions.vote("atlas", "poll_1", 1, OPERATOR),
    actions.vote("atlas", "poll_1", 1, OPERATOR),
  ]);
  assert.equal(calls.length, 1, "the transport is called exactly once");
  assert.deepEqual(calls[0], {
    room: "atlas",
    pollId: "poll_1",
    choice: 1,
    voter: OPERATOR,
  });
  assert.equal(first.ran, true);
  assert.equal(second.ran, false, "the duplicate reports that it did not run");
  assert.equal(actions.isBusy("poll_1"), false, "the guard clears after settling");

  // Both surfaces call the one workspace handler, and the raw client has a
  // single call site (inside the shared action factory).
  assert.match(POLLS, /voteRoomPoll\(poll\.id, /);
  assert.match(TRANSCRIPT, /voteRoomPoll\([^,]+, /);
  // The raw clients are never called directly by the workspace; the shared
  // factory is the only place they are invoked.
  assert.doesNotMatch(HOOK, /voteRoomPollRequest\(/);
  assert.doesNotMatch(HOOK, /closeRoomPollRequest\(/);
  assert.match(HOOK, /vote: voteRoomPollRequest\b/);
  assert.match(HOOK, /close: closeRoomPollRequest\b/);
  assert.equal(occurrences(POLL_ACTIONS, /transport\.vote\(/g), 1);
  assert.equal(occurrences(POLL_ACTIONS, /transport\.close\(/g), 1);
  assert.match(HOOK, /createPollActions\(\{/);
});

test("an action on a poll that is already updating reports busy instead of firing twice", async () => {
  const { createPollActions } = pollActionsModule;
  let releaseVote;
  const gate = new Promise((resolve) => {
    releaseVote = resolve;
  });
  const calls = [];
  const actions = createPollActions({
    vote: async (room, pollId, choice, voter) => {
      calls.push(["vote", room, pollId, choice, voter]);
      await gate;
      return null;
    },
    close: async (room, pollId, actor) => {
      calls.push(["close", room, pollId, actor]);
      return null;
    },
  });

  // A close confirmed from the transcript while the tab's vote is in flight:
  // the two surfaces share one guard, so the second action must not reach the
  // transport - and it must say why, or the UI closes as if it had worked.
  const vote = actions.vote("atlas", "poll_1", 0, OPERATOR);
  const close = await actions.close("atlas", "poll_1", OPERATOR);
  assert.deepEqual(
    calls,
    [["vote", "atlas", "poll_1", 0, OPERATOR]],
    "the close never reached the transport",
  );
  assert.equal(close.ran, false);
  assert.equal(close.reason, "busy", "the caller is told why nothing happened");
  assert.equal(actions.isBusy("poll_1"), true);

  releaseVote();
  await vote;
  assert.equal(actions.isBusy("poll_1"), false, "the guard clears after settling");
  // The reason is surfaced, not swallowed: both handlers reject on it, so the
  // card and the confirm dialog render it inline instead of a silent no-op.
  assert.match(HOOK, /if \(!result\.ran\)[\s\S]{0,80}throw new Error/);
});

/* -- 3. the creation sheet ------------------------------------------------ */

test("the creation sheet refuses a blank question or fewer than two options", async () => {
  const { submitPollDraft } = pollRules;
  let created = 0;
  const create = async (question, options) => {
    created += 1;
    return { question, options };
  };

  let result = await submitPollDraft("   ", ["A", "B"], create);
  assert.equal(result.ok, false);
  assert.match(result.reason, /question/i);

  result = await submitPollDraft("Ship it?", ["A", "   "], create);
  assert.equal(result.ok, false);
  assert.match(result.reason, /two options/);

  result = await submitPollDraft(
    "Ship it?",
    ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K"],
    create,
  );
  assert.equal(result.ok, false);
  assert.match(result.reason, /at most 10/);

  result = await submitPollDraft("Ship it?", ["A", "A"], create);
  assert.equal(result.ok, false);
  assert.match(result.reason, /distinct/);

  assert.equal(created, 0, "no poll is created on invalid input");

  result = await submitPollDraft("  Ship it?  ", [" A ", "B", "  "], create);
  assert.equal(result.ok, true);
  assert.equal(created, 1, "one create for one valid submit");
  assert.equal(result.poll.question, "Ship it?");
  assert.deepEqual(result.poll.options, ["A", "B"]);
});

test("the sheet is a real dialog with fields, add/remove, limits, busy and the server error inline", () => {
  assert.match(POLL_COMPOSER, /<Dialog/);
  assert.match(POLL_COMPOSER, /Ask the room…/);
  assert.match(POLL_COMPOSER, /Option A, Option B, Option C/);
  assert.match(POLL_COMPOSER, /Add option/);
  assert.match(POLL_COMPOSER, /Remove option/);
  assert.match(POLL_COMPOSER, /POLL_MIN_OPTIONS/);
  assert.match(POLL_COMPOSER, /POLL_MAX_OPTIONS/);
  assert.match(POLL_COMPOSER, /submitPollDraft\(/);
  assert.match(POLL_COMPOSER, /Creating…/);
  assert.match(POLL_COMPOSER, /role="alert"/);
  assert.match(
    POLL_COMPOSER,
    /catch \(e\)[\s\S]{0,200}setServerError\(errMsg\(e\)\)/,
    "the server's reason is kept and rendered, not swallowed",
  );
  // The dialog never calls the raw client itself; the workspace does.
  assert.doesNotMatch(POLL_COMPOSER, /createRoomPoll\(/);
  assert.match(POLLS, /<PollComposer/);
  assert.match(POLLS, /createRoomPoll\(question, options\)/);
  assert.match(HOOK, /if \(pollCreateInFlight\.current\)/);
});

/* -- 4. the Polls tab ---------------------------------------------------- */

test("the Polls tab keeps loading, error+Retry and empty distinct, and a poll's failure stays local", () => {
  assert.match(POLLS, /railReadState\(/);
  const errorAt = POLLS.indexOf('=== "error"');
  const loadingAt = POLLS.indexOf('=== "loading"', errorAt);
  const emptyAt = POLLS.indexOf('=== "empty"', loadingAt);
  assert.ok(errorAt > -1 && loadingAt > errorAt && emptyAt > loadingAt);
  const errorBranch = POLLS.slice(errorAt, loadingAt);
  assert.match(errorBranch, /<ErrorBox/);
  assert.match(errorBranch, /onRetry=/);
  assert.doesNotMatch(errorBranch, /<EmptyState/);
  assert.match(POLLS.slice(loadingAt, emptyAt), /<SkeletonList/);
  assert.match(POLLS.slice(emptyAt), /<EmptyState/);

  // Each poll is its own card with its own busy/error state, so a failed vote
  // on one row can never replace the list with one error screen.
  assert.match(POLLS, /polls\.map\(\(poll\)/);
  assert.match(POLL_CARD, /const \[busy, setBusy\] = useState/);
  assert.match(POLL_CARD, /const \[error, setError\] = useState/);
  assert.match(POLL_CARD, /<ConfirmDialog/);
});

/* -- 5. the Files tab ---------------------------------------------------- */

test("the Files tab lists real thread uploads or states that room files are not reported", () => {
  assert.match(FILES, /import \{[^}]*\blistUploads\b[^}]*\} from "@\/lib\/files"/);
  assert.match(FILES, /Room files are not reported yet/);
  assert.match(FILES, /workspaceViewUrlFor\("files"\)/);
  // The only thread id this workspace knows is the shell's prop; the read is
  // enabled only when the open conversation actually has one.
  assert.match(FILES, /model\.props\.threadId/);
  assert.match(FILES, /listUploads\(threadId\)/);
  // Rows come from the read, field by field - never from a fixture.
  assert.match(FILES, /read\.value\.map/);
  for (const field of ["file.name", "file.size", "file.type"]) {
    assert.ok(FILES.includes(field), `a row shows ${field}`);
  }
  for (const invented of [
    "api-contract.md",
    "board-snapshot.png",
    "standup-notes.md",
  ]) {
    assert.ok(!FILES.includes(invented), `no invented row: ${invented}`);
  }
});

test("the Files tab keeps its reason to one sentence and leaves the link to act", () => {
  assert.match(FILES, /No room files/);
  assert.ok(
    !FILES.includes("Open the Files view for the real listings"),
    "the action link is the way out; the hint does not repeat it",
  );
});

test("New poll stays reachable in every poll-list state", () => {
  const actionAt = POLLS.indexOf("New poll");
  assert.ok(actionAt > -1, "the action is rendered");
  for (const state of ['=== "error"', '=== "loading"', '=== "empty"']) {
    const stateAt = POLLS.indexOf(state);
    assert.ok(stateAt > -1, `the ${state} branch exists`);
    assert.ok(
      stateAt < actionAt,
      `the action renders after the ${state} branch instead of inside it`,
    );
  }
  assert.ok(
    actionAt < POLLS.indexOf("<PollComposer"),
    "the sheet is mounted from the action it opens",
  );
});

/* -- 6. Details retention ------------------------------------------------ */

const RETAINED_DETAILS = [
  "Room details",
  "Room id",
  "Kind",
  "Members",
  "Room metadata",
  "Created",
  "Lifecycle",
  "Project",
  "Company",
  "Recent team events",
  "Room actions",
  "Delete group",
  "Close conversation",
  "GroupProfilePanel",
  "ConfirmDialog",
];

test("Details retains every old row and action, with its confirms", () => {
  for (const label of RETAINED_DETAILS) {
    assert.ok(DETAILS.includes(label), `the "${label}" row/action must survive`);
  }
  assert.match(DETAILS, /<ConfirmDialog/);
  assert.equal(occurrences(DETAILS, /<ConfirmDialog/g), 2);
  assert.match(DETAILS, /title="Close this conversation\?"/);
  assert.match(DETAILS, /title="Delete this group\?"/);
  // The old reads stay wired.
  for (const call of [
    "deleteRoom(",
    "load(",
    "openRoom(",
    "groupProjects",
    "groupCompanies",
    "activeMembers",
    "activeRoster",
    "eventsError",
    "treeError",
  ]) {
    assert.ok(DETAILS.includes(call), `${call} must still be used by Details`);
  }
});

test("Details turns the bound project and company into real links", () => {
  assert.match(DETAILS, /companyViewUrl\(/);
  assert.match(DETAILS, /<a\b/);
  assert.match(
    DETAILS,
    /projectViewUrl\(|onOpenProjectDetails/,
    "the project opens through the workspace link or the section handler",
  );
  // The metadata section still names the fields it cannot read instead of
  // rendering an empty value: an absent field is passed as null to DetailRow,
  // which owns the "not reported" wording.
  assert.match(DETAILS, /<DetailRow/);
  assert.match(DETAILS, /\?\? null\)/);
});

test("Details says a missing metadata field once, with its reason", () => {
  // Fields the group tree answered keep their labelled row; the rest are
  // named in one sentence instead of four rows each reading "not reported".
  assert.match(DETAILS, /const metadataFields/);
  assert.match(DETAILS, /\.filter\(\(field\) => !field\.value\)/);
  assert.match(DETAILS, /metadataFields\.map/);
  assert.match(DETAILS, /Not reported by the group tree:/);
});

/* -- 7. house rules ------------------------------------------------------ */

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
  ["poll-card.ts", POLL_RULES],
  ["poll-actions.ts", POLL_ACTIONS],
  ["PollCard.tsx", POLL_CARD],
  ["PollComposer.tsx", POLL_COMPOSER],
  ["PollsPanel.tsx", POLLS],
  ["FilesPanel.tsx", FILES],
  ["DetailsPane.tsx", DETAILS],
  ["RoomTranscript.tsx", TRANSCRIPT],
  ["useMessagesWorkspace.ts", HOOK],
];

test("the new modules add no suppressed or unsafe construct", () => {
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
