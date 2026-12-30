// bot-logs-view.test.mjs — per-bot logs: the planned Gateway contract, the
// tolerant parser, the pure filters and the panel that renders them.
//
// There is no per-bot logs route in this Gateway today (the only logs surface
// in the tree is `GET /api/jobs/{job_id}/logs`). So the contract these tests
// pin is the planned one:
//
//   GET /api/bots/{name}/logs?level=&component=&limit=
//     -> { lines: [{ at, level, component, message }], next_cursor? }
//
// The rules that matter: a field the Gateway did not send is never invented
// (missing `at` is "not reported", an unrecognized level is "unknown"), a
// non-array is an empty page rather than a crash, and a 404 is the honest
// "this Gateway does not report per-bot logs" state instead of fabricated
// lines.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const http = await import(httpUrl);
const logs = await import(moduleUrl("bot-logs", { stubs: { "./http": httpUrl } }));

const page = (body) => logs.parseBotLogsPage(body);
const lines = (body) => logs.parseBotLogLines(body);

/** Install one stub response for the next transport call. */
function respondWith(handler) {
  http.setHttpHandler(handler);
}

/* ── The parser: tolerant, and never inventive ─────────────────────────── */

test("the parser maps the planned logs envelope", () => {
  const parsed = page({
    lines: [
      { at: "2026-12-01T00:00:00Z", level: "INFO", component: "gateway", message: "started" },
      { at: "2026-12-01T00:00:01Z", level: "error", component: "agent", message: "boom" },
    ],
    next_cursor: "cursor-2",
  });
  assert.deepEqual(parsed, {
    available: true,
    lines: [
      { at: "2026-12-01T00:00:00Z", level: "info", component: "gateway", message: "started" },
      { at: "2026-12-01T00:00:01Z", level: "error", component: "agent", message: "boom" },
    ],
    next_cursor: "cursor-2",
  });
});

test("a missing field stays absent instead of taking a plausible default", () => {
  const [line] = lines({ lines: [{}] });
  assert.deepEqual(line, {
    at: "not reported",
    level: "unknown",
    component: null,
    message: null,
  });
});

test("an unrecognized level is 'unknown', never guessed from its spelling", () => {
  for (const level of ["TRACE", "verbose", "WARNING", "fatal", 3, null, { name: "warn" }]) {
    assert.equal(
      lines({ lines: [{ level }] })[0].level,
      "unknown",
      `level ${JSON.stringify(level)}`,
    );
  }
  assert.equal(lines({ lines: [{ level: "Warn" }] })[0].level, "warn");
  assert.equal(lines({ lines: [{ level: "ERROR" }] })[0].level, "error");
  assert.equal(lines({ lines: [{ level: "debug" }] })[0].level, "debug");
});

test("a missing or non-string at reads 'not reported'", () => {
  assert.equal(lines({ lines: [{}] })[0].at, "not reported");
  assert.equal(lines({ lines: [{ at: 1730000000 }] })[0].at, "not reported");
  assert.equal(lines({ lines: [{ at: "   " }] })[0].at, "not reported");
  assert.equal(lines({ lines: [{ at: "2026-12-01T00:00:00Z" }] })[0].at, "2026-12-01T00:00:00Z");
});

test("plausible alternative keys are not silently read as the contract fields", () => {
  // A timestamp is not `at`, a severity is not `level`, a source is not
  // `component` and a msg is not `message`: reading them would render fields
  // the Gateway never reported under the contract's names.
  const [line] = lines({
    lines: [
      { timestamp: "2026-12-01T00:00:00Z", severity: "error", source: "agent", msg: "boom", id: 7 },
    ],
  });
  assert.deepEqual(line, {
    at: "not reported",
    level: "unknown",
    component: null,
    message: null,
  });
});

test("a non-array lines value is an empty page, not a crash", () => {
  for (const body of [
    null,
    undefined,
    42,
    "lines",
    { lines: "nope" },
    { lines: {} },
    { lines: null },
  ]) {
    assert.deepEqual(page(body).lines, [], `body ${JSON.stringify(body)}`);
    assert.equal(page(body).available, true);
  }
});

test("a bare array is accepted as the lines list", () => {
  assert.equal(lines([{ message: "one" }]).length, 1);
  assert.equal(lines([{ message: "one" }])[0].message, "one");
});

test("non-object rows are skipped; a string row is its own message", () => {
  const parsed = lines({ lines: [42, null, [], { message: "kept" }, "plain line"] });
  assert.deepEqual(parsed, [
    { at: "not reported", level: "unknown", component: null, message: "kept" },
    { at: "not reported", level: "unknown", component: null, message: "plain line" },
  ]);
});

test("next_cursor is the server's string or null, never a coerced value", () => {
  assert.equal(page({ lines: [], next_cursor: "c1" }).next_cursor, "c1");
  for (const cursor of ["", "   ", 5, null, {}, []]) {
    assert.equal(
      page({ lines: [], next_cursor: cursor }).next_cursor,
      null,
      `cursor ${JSON.stringify(cursor)}`,
    );
  }
});

/* ── The filters: rank, search, component ──────────────────────────────── */

const sample = [
  { at: "t1", level: "debug", component: "gateway", message: "cache warm" },
  { at: "t2", level: "info", component: "Gateway", message: "request served" },
  { at: "t3", level: "warn", component: "agent", message: "slow DISK read" },
  { at: "t4", level: "error", component: "agent", message: "disk full" },
  { at: "t5", level: "unknown", component: null, message: "mystery" },
];

test("level ranks order debug < info < warn < error, and unknown has no rank", () => {
  assert.ok(logs.levelRank("debug") < logs.levelRank("info"));
  assert.ok(logs.levelRank("info") < logs.levelRank("warn"));
  assert.ok(logs.levelRank("warn") < logs.levelRank("error"));
  assert.equal(logs.levelRank("unknown"), null);
});

test("a level filter keeps that rank and above; ALL keeps everything", () => {
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "", search: "" }).map((l) => l.level),
    ["debug", "info", "warn", "error", "unknown"],
  );
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "WARN", component: "", search: "" }).map((l) => l.level),
    ["warn", "error"],
  );
  // An unknown level is not claimed to be at or above any rank.
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "DEBUG", component: "", search: "" }).map((l) => l.level),
    ["debug", "info", "warn", "error"],
  );
});

test("search is case-insensitive over the reported fields", () => {
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "", search: "DISK" }).map((l) => l.at),
    ["t3", "t4"],
  );
  assert.deepEqual(
    logs
      .filterLogLines(sample, { level: "ALL", component: "", search: "gateway" })
      .map((l) => l.at),
    ["t1", "t2"],
  );
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "", search: "error" }).map((l) => l.at),
    ["t4"],
  );
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "", search: "  " }).length,
    5,
  );
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "", search: "no-such-text" }),
    [],
  );
});

test("the component filter is exact and case-insensitive, and never matches an absent component", () => {
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "AGENT", search: "" }).map((l) => l.at),
    ["t3", "t4"],
  );
  assert.deepEqual(
    logs.filterLogLines(sample, { level: "ALL", component: "gate", search: "" }).map((l) => l.at),
    [],
  );
  assert.deepEqual(
    logs
      .filterLogLines(sample, { level: "ALL", component: "gateway", search: "" })
      .map((l) => l.at),
    ["t1", "t2"],
  );
  assert.equal(logs.matchesComponent(null, "gateway"), false);
  assert.equal(logs.matchesComponent(null, "  "), true);
});

test("filters compose and keep the input order", () => {
  const out = logs.filterLogLines(sample, { level: "WARN", component: "agent", search: "disk" });
  assert.deepEqual(
    out.map((l) => l.at),
    ["t3", "t4"],
  );
});

/* ── Tail merging: dedupe by cursor, never by guessed content ──────────── */

test("merging the same cursor twice is a no-op", () => {
  const first = logs.mergeLogTail(logs.emptyLogTail(), {
    lines: sample.slice(0, 2),
    next_cursor: "c1",
  });
  assert.equal(first.lines.length, 2);
  assert.equal(first.cursor, "c1");
  const again = logs.mergeLogTail(first, { lines: sample.slice(0, 2), next_cursor: "c1" });
  assert.equal(again, first, "the same page must not be appended twice");
});

test("a new cursor appends, and a page without a cursor keeps the last known cursor", () => {
  const first = logs.mergeLogTail(logs.emptyLogTail(), {
    lines: sample.slice(0, 2),
    next_cursor: "c1",
  });
  const second = logs.mergeLogTail(first, { lines: sample.slice(2, 3), next_cursor: "c2" });
  assert.equal(second.lines.length, 3);
  assert.equal(second.cursor, "c2");
  const third = logs.mergeLogTail(second, { lines: sample.slice(3, 4), next_cursor: null });
  assert.equal(third.lines.length, 4);
  assert.equal(third.cursor, "c2", "an omitted cursor is not a reset");
});

test("repeated line content under a different cursor is kept: only the cursor dedupes", () => {
  const first = logs.mergeLogTail(logs.emptyLogTail(), { lines: [sample[0]], next_cursor: "c1" });
  const second = logs.mergeLogTail(first, { lines: [sample[0]], next_cursor: "c2" });
  assert.equal(second.lines.length, 2, "identical content is not proof the line is the same");
});

/* ── The client: the planned route, 404 versus a real failure ──────────── */

test("fetchBotLogs reads the planned route with an encoded name and only real filters", async () => {
  const calls = [];
  respondWith(async (path) => {
    calls.push(path);
    return { lines: [] };
  });

  await logs.fetchBotLogs("a/b", { level: "WARN", component: "gateway", limit: 50 });
  assert.equal(calls[0], "/bots/a%2Fb/logs?level=warn&component=gateway&limit=50");

  await logs.fetchBotLogs("quill", { level: "ALL", component: "   ", limit: 100 });
  assert.equal(calls[1], "/bots/quill/logs?limit=100");

  await logs.fetchBotLogs("quill");
  assert.equal(calls[2], "/bots/quill/logs");
});

test("fetchBotLogs parses the answer through the tolerant parser", async () => {
  respondWith(async () => ({
    lines: [{ at: "t1", level: "WARN", component: "agent", message: "slow" }],
    next_cursor: "c9",
  }));
  const parsed = await logs.fetchBotLogs("quill");
  assert.deepEqual(parsed.lines, [
    { at: "t1", level: "warn", component: "agent", message: "slow" },
  ]);
  assert.equal(parsed.next_cursor, "c9");
});

test("a 404 is the honest unavailable state with no fabricated lines", async () => {
  respondWith(async () => {
    throw new http.ApiError(404, "Not found");
  });
  const parsed = await logs.fetchBotLogs("quill");
  assert.deepEqual(parsed, { available: false, lines: [], next_cursor: null });
  assert.equal(
    logs.logsUnavailableNotice(parsed),
    "Per-bot logs are not reported by this Gateway.",
  );
  assert.equal(logs.logsUnavailableNotice({ available: true, lines: [], next_cursor: null }), null);
});

test("a non-404 failure is rethrown so the panel can show errMsg's reason", async () => {
  respondWith(async () => {
    throw new http.ApiError(500, "gateway exploded");
  });
  await assert.rejects(() => logs.fetchBotLogs("quill"), /gateway exploded/);
});

/* ── The panel ─────────────────────────────────────────────────────────── */

const panel = readFileSync(
  new URL("../../src/components/bots/settings/BotLogsPanel.tsx", import.meta.url),
  "utf8",
);

test("the panel uses useAsyncRead and an explicit Refresh, with no invented poll loop", () => {
  assert.match(panel, /useAsyncRead/);
  assert.match(panel, /reload\(\)/);
  assert.match(panel, /Refresh/);
  assert.doesNotMatch(panel, /setInterval|setTimeout/);
});

test("the panel offers the requested level and limit choices", () => {
  assert.match(panel, /BOT_LOG_LEVEL_FILTERS/);
  assert.match(panel, /BOT_LOG_LIMITS/);
  for (const level of ["ALL", "DEBUG", "INFO", "WARN", "ERROR"]) {
    assert.match(
      readFileSync(new URL("../../src/lib/bot-logs.ts", import.meta.url), "utf8"),
      new RegExp(`"${level}"`),
    );
  }
  for (const limit of ["50", "100", "200", "500"]) {
    assert.match(
      readFileSync(new URL("../../src/lib/bot-logs.ts", import.meta.url), "utf8"),
      new RegExp(`\\b${limit}\\b`),
    );
  }
});

test("the panel renders the honest unavailable banner and disables the viewer", () => {
  assert.match(panel, /logsUnavailableNotice/);
  assert.match(panel, /disabled=\{unavailable\}/);
});

test("the panel has an empty state, an error state through errMsg, and severity colours", () => {
  assert.match(panel, /[Nn]o log lines reported/);
  assert.match(panel, /errMsg/);
  assert.match(panel, /read\.reason/);
  assert.match(panel, /LEVEL_TONE/);
  assert.match(panel, /line\.component \?\? "not reported"/);
  assert.match(panel, /line\.message \?\? "not reported"/);
});
