// bot-liveness-honesty.test.mjs - a null heartbeat is not a healthy bot.
//
// The defect (TRU-5)
// ------------------
// The fleet health strip rendered "Healthy 13, score 1.00" while all 13 bots
// had null heartbeats and `/api/workers` said `liveness_unknown: 13`. The
// summary block said healthy because the pre-fix engine counted every alive,
// unpaused bot as healthy whenever it had no heartbeat age to compare, and the
// strip trusted the summary over the rows it had just received.
//
// What is pinned here
// --------------------
// 1. A row that says `healthy` with no heartbeat age is classified `idle`,
//    never healthy - the same word the fixed engine writes.
// 2. Row-derived counters and the score come from the rows, so a stale
//    summary cannot make the strip contradict them.
// 3. No score is shown when no row carries a heartbeat: "not measurable" is
//    not "1.00".
// 4. Responsiveness is a word, not a boolean: a true flag over a null
//    heartbeat is "not measured", never "responsive".
// 5. The strip itself, rendered through react-dom/server, prints no green
//    healthy cell, no 1.00 and no "responsive" claim for that fleet.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { lucideReactUrl as lucideUrl } from "../support/lucide-entry.mjs";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) =>
  require("node:url").pathToFileURL(require.resolve(specifier)).href;
const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;
const load = (code) => import(dataUrl(code));

/* ── the real modules, with only the transport stubbed ─────────────────────── */

const apiClientStub = `
export async function apiFetch() { throw new Error("no transport in this test"); }
`;

const timeCode = transpile(read("../../src/lib/time.ts"));
const envelopeCode = transpile(read("../../src/lib/api-envelope.ts"));
const statusCode = transpile(read("../../src/lib/bot-working-status.ts"))
  .replace(/from\s+"\.\/api-client"/, `from "${dataUrl(apiClientStub)}"`)
  .replace(/from\s+"\.\/api-envelope"/, `from "${dataUrl(envelopeCode)}"`)
  .replace(/from\s+"\.\/time"/, `from "${dataUrl(timeCode)}"`);
const statusUrl = dataUrl(statusCode);
const status = await load(statusCode);

/** A health row exactly as the pre-fix engine wrote it: healthy, no heartbeat. */
const row = (over = {}) => ({
  bot_name: "coder",
  status: "active",
  liveness: "healthy",
  is_responsive: true,
  active_task_id: null,
  last_heartbeat: null,
  seconds_since_heartbeat: null,
  heartbeat_parse_error: false,
  lease_expired: false,
  ...over,
});

const BOT = { name: "coder", last_active: "2026-10-09T09:00:00+00:00" };

/* ── 1. The classification ───────────────────────────────────────────────── */

test("a healthy word with no heartbeat is idle, not healthy", () => {
  assert.equal(status.measuredLiveness(row()), "idle");
  assert.equal(
    status.measuredLiveness(row({ seconds_since_heartbeat: 3 })),
    "healthy",
    "a measured fresh heartbeat keeps the word",
  );
  assert.equal(
    status.measuredLiveness(row({ liveness: "unknown", heartbeat_parse_error: true })),
    "unknown",
    "an unreadable timestamp stays unknown",
  );
  assert.equal(
    status.measuredLiveness(row({ liveness: "dead", seconds_since_heartbeat: 900 })),
    "dead",
    "every other word travels verbatim",
  );
});

test("thirteen null-heartbeat bots are thirteen idle rows and zero healthy", () => {
  const rows = Array.from({ length: 13 }, (_, index) =>
    row({ bot_name: `bot${index}` }),
  );
  const counts = status.healthCountsFromRows(rows);
  assert.equal(counts.total, 13);
  assert.equal(counts.healthy, 0, "nothing answered, so nothing is healthy");
  assert.equal(counts.idle, 13);
  assert.equal(counts.dead, 0, "no heartbeat ever is not 'heartbeat over five minutes ago'");
});

/* ── 2. The score ────────────────────────────────────────────────────────── */

test("the score is not measurable when no row carries a heartbeat", () => {
  assert.equal(
    status.measuredFleetHealthScore(Array.from({ length: 13 }, () => row())),
    null,
    "a fleet that never heartbeated has no measurement to score",
  );
  assert.equal(status.measuredFleetHealthScore([]), null);
});

test("a measurable fleet scores exactly the share of rows a heartbeat proves healthy", () => {
  const rows = [
    row({ seconds_since_heartbeat: 5 }),
    row({ bot_name: "b", liveness: "stale", seconds_since_heartbeat: 120 }),
    row({ bot_name: "c", liveness: "dead", seconds_since_heartbeat: 900 }),
  ];
  assert.equal(status.measuredFleetHealthScore(rows), 1 / 3);
});

/* ── 3. The card sentence ───────────────────────────────────────────────── */

test("a null heartbeat is never reported as responsive", () => {
  const s = status.workingStatusFor(BOT, row({ is_responsive: true }));
  assert.equal(s.key, "idle");
  assert.equal(s.working, false);
  assert.doesNotMatch(s.detail, /\bresponsive\b/, "a boolean over no heartbeat is not an answer");
  assert.match(s.detail, /responsiveness not measured \(no heartbeat\)/);
  assert.match(s.detail, /no heartbeat recorded/);
});

test("the idle verdict names the task it cannot prove is running", () => {
  const s = status.workingStatusFor(BOT, row({ active_task_id: "run_9" }));
  assert.equal(s.key, "idle");
  assert.equal(s.working, false);
  assert.match(s.detail, /run_9/);
  assert.match(s.detail, /cannot be shown as working/);
});

/* ── 4. The strip, rendered ─────────────────────────────────────────────── */



const statTileCode = transpile(
  read("../../src/components/bots/StatTile.tsx"),
  { jsx: ts.JsxEmit.ReactJSX },
).replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`);

const stripCode = transpile(
  read("../../src/components/bots/BotLivenessStrip.tsx"),
  { jsx: ts.JsxEmit.ReactJSX },
)
  .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
  .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
  .replace(/from\s+"lucide-react"/, `from "${lucideUrl}"`)
  .replace(
    /from\s+"@\/components\/ui"/,
    `from "${dataUrl("export function ErrorBox() { return null; }")}"`,
  )
  .replace(/from\s+"@\/lib\/bot-working-status"/, `from "${statusUrl}"`)
  .replace(/from\s+"\.\/StatTile"/, `from "${dataUrl(statTileCode)}"`);

const strip = await load(stripCode);
const { createElement } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));
const renderStrip = (props) =>
  renderToStaticMarkup(createElement(strip.BotLivenessStrip, props));

const overview = (over = {}) => ({
  summary: {
    total: 13,
    healthy: 13,
    stale: 0,
    stalled: 0,
    dead: 0,
    sleeping: 0,
    suspended: 0,
    archived: 0,
  },
  fleet_health_score: 1,
  timestamp: "2026-12-17T10:00:00+00:00",
  stalled_workers: [],
  bots: Array.from({ length: 13 }, (_, index) => row({ bot_name: `bot${index}` })),
  ...over,
});

test("the strip prints no healthy count and no perfect score over null heartbeats", () => {
  const markup = renderStrip({ state: "ok", overview: overview() });
  assert.doesNotMatch(markup, /1\.00/, "the reported score must not be shown");
  assert.match(markup, /not measurable/);
  assert.match(
    markup,
    /leading-none">0<\/div><div[^>]*>Healthy/,
    "Healthy must render the measured 0",
  );
  assert.match(
    markup,
    /leading-none">13<\/div><div[^>]*>Idle/,
    "the thirteen unmeasured bots are named idle",
  );
  assert.doesNotMatch(
    markup,
    /bg-agent-status-online\/10 text-agent-status-online/,
    "a green healthy cell over a null-heartbeat fleet is the claim being removed",
  );
});

test("the strip counts from the rows, so a stale summary cannot contradict them", () => {
  const markup = renderStrip({
    state: "ok",
    overview: overview({
      // A summary that still claims a perfect fleet beside two honest rows.
      bots: [
        row({ bot_name: "fresh", seconds_since_heartbeat: 5 }),
        row({ bot_name: "silent" }),
      ],
    }),
  });
  assert.match(
    markup,
    /leading-none">1<\/div><div[^>]*>Healthy/,
    "one of the two rows is healthy, not the summary's 13",
  );
  assert.match(markup, /0\.50/, "the score is the rows' own share");
});

test("with no rows the strip still renders the server summary and its own score state", () => {
  const markup = renderStrip({
    state: "ok",
    overview: overview({ bots: [], fleet_health_score: null }),
  });
  assert.match(markup, /not reported/, "an absent score is a word, not 0.00");
  assert.match(
    markup,
    /Idle — not reported/,
    "a counter with no rows behind it is never invented as 0",
  );
});

test("with no rows, a paused summary is disclosed instead of dropped", () => {
  const markup = renderStrip({
    state: "ok",
    overview: overview({
      summary: { total: 2, healthy: 1, paused: 1 },
      bots: [],
      fleet_health_score: 0.5,
    }),
  });
  assert.match(
    markup,
    /1 paused/,
    "the Gateway reported a paused bot; the grid has no cell for it, so it must be named",
  );
});

/* ── 5. Rows the grid has no cell for ───────────────────────────────────── */

test("rows the grid has no cell for are disclosed, never dropped", () => {
  const markup = renderStrip({
    state: "ok",
    overview: overview({
      bots: [
        row({ bot_name: "fresh", seconds_since_heartbeat: 5 }),
        row({ bot_name: "broken", liveness: "unknown", heartbeat_parse_error: true }),
        row({ bot_name: "odd", liveness: "hibernating" }),
        row({ bot_name: "stopped", liveness: "paused" }),
        row({ bot_name: "resting", liveness: "suspended" }),
        row({ bot_name: "retired", liveness: "archived" }),
      ],
    }),
  });
  assert.match(markup, /data-unshown-states/, "the line must exist when rows land outside the grid");
  assert.match(markup, /1 paused/);
  assert.match(markup, /1 suspended/);
  assert.match(markup, /1 archived/);
  assert.match(
    markup,
    /2 with no readable liveness state/,
    "an unreadable heartbeat and an unknown word are named, never counted as 0 or painted green",
  );
});

test("no unshown-states line when every row has a cell", () => {
  const markup = renderStrip({
    state: "ok",
    overview: overview({ bots: [row({ seconds_since_heartbeat: 5 })] }),
  });
  assert.doesNotMatch(markup, /data-unshown-states/);
});

/* ── 6. Stalled worker names ────────────────────────────────────────────── */

test("the strip lists the stalled names the Gateway sent as strings", () => {
  // The wire sends `stalled_workers: ["coder"]` (bot-name strings), so this
  // renders the normalized overview, not a hand-built row list.
  const normalized = status.normalizeHealthOverview({
    summary: { total: 2, stalled: 1 },
    bots: [
      row({
        bot_name: "coder",
        liveness: "stalled",
        lease_expired: true,
        seconds_since_heartbeat: 30,
      }),
    ],
    stalled_workers: ["coder"],
  });
  const markup = renderStrip({ state: "ok", overview: normalized });
  assert.match(markup, /stalled: coder/, "the names are the point of the line");
  assert.doesNotMatch(markup, /stalled worker names not reported/);
});

test("an omitted stalled list is disclosed when the stalled count is not zero", () => {
  const normalized = status.normalizeHealthOverview({
    summary: { total: 1, stalled: 1 },
  });
  const markup = renderStrip({ state: "ok", overview: normalized });
  assert.match(markup, /stalled worker names not reported/);
});
