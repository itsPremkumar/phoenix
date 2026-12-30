// usage-records-table.test.mjs — the Usage view reported aggregates only.
//
// `GET /api/usage` has returned the individual `usage_record` rows (owner-scoped
// `data[]`, `limit` capped at 500) since the route exists, and the repository
// contract has `list_usage_records`. Nothing in the frontend ever called it:
// `fetchConsoleUsage` only reads `/usage/dashboard`, so 92 persisted records
// were invisible and the audit (crud-coverage-2026-12-06.md) marked the entity
// partial. This pins the record client and the table that consumes it.
//
// The honesty rules matter more than the layout here: a row the server did not
// price carries `cost_micros: null` + `cost_unknown: true` (AL-06), and that is
// NOT a measured 0. A missing field stays null so the view can say "not
// reported" instead of inventing a model, provider or token count.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const toDataUrl = (source) => `data:text/javascript;charset=utf-8,${encodeURIComponent(source)}`;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
  }).outputText;

/** http.ts stub: records every request path and answers from a test handler. */
const makeHttp = () => {
  const state = { paths: [], handler: async () => ({}) };
  const src = `
let state = null;
export function __set(s) { state = s; }
export async function get(path) {
  state.paths.push(path);
  return state.handler(path);
}
export async function send() { return {}; }
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const k of keys) if (body && typeof body === "object" && Array.isArray(body[k])) return body[k];
  return [];
}
export function pick(obj, keys, fallback) {
  for (const k of keys) if (obj && obj[k] !== undefined && obj[k] !== null) return obj[k];
  return fallback;
}
`;
  return { url: toDataUrl(src), state };
};

const http = makeHttp();
const httpModule = await import(http.url);
httpModule.__set(http.state);

function reply(payload) {
  http.state.paths = [];
  http.state.handler = async () => payload;
}

function fail(message) {
  http.state.paths = [];
  http.state.handler = async () => {
    throw new Error(message);
  };
}

const { fetchConsoleUsageRecords } = await import(
  toDataUrl(
    transpile(read("../../src/lib/workspace.ts")).replace(
      /from\s+"\.\/http"/,
      `from "${http.url}"`,
    ),
  )
);

/** One row exactly as phoenix-models' usage_response_json serializes it. */
const FULL_ROW = {
  id: "usage_record:1",
  ts: "2026-12-10T09:30:00Z",
  provider: "openai",
  model: "gpt-5",
  run_id: "run:1",
  input_tokens: 1200,
  output_tokens: 340,
  cached: 100,
  reasoning: 20,
  cost_micros: 12_500,
  cost_unknown: false,
  latency_ms: 42,
  ok: true,
  error_kind: null,
};

/* ══ the client ═══════════════════════════════════════════════════════════ */

test("the records client reads the `data` envelope the route sends", async () => {
  reply({ scope: { run_id: null }, totals: { requests: 1 }, data: [FULL_ROW] });
  const rows = await fetchConsoleUsageRecords();
  assert.deepEqual(rows, [
    {
      id: "usage_record:1",
      at: "2026-12-10T09:30:00Z",
      runId: "run:1",
      provider: "openai",
      model: "gpt-5",
      inputTokens: 1200,
      outputTokens: 340,
      costMicros: 12_500,
      costUnknown: false,
    },
  ]);
  assert.deepEqual(http.state.paths, ["/usage?limit=100"]);
});

test("the run filter and a caller limit travel in the query", async () => {
  reply({ data: [] });
  await fetchConsoleUsageRecords(25, "run-9");
  assert.deepEqual(http.state.paths, ["/usage?limit=25&run_id=run-9"]);
});

test("the limit is clamped onto the route's 1..500 window", async () => {
  reply({ data: [] });
  await fetchConsoleUsageRecords(0);
  await fetchConsoleUsageRecords(9999);
  assert.deepEqual(http.state.paths, ["/usage?limit=1", "/usage?limit=500"]);
});

test("an unpriced row keeps cost null and says so — it is never 0", async () => {
  reply({ data: [{ ...FULL_ROW, cost_micros: null, cost_unknown: true }] });
  const [row] = await fetchConsoleUsageRecords();
  assert.equal(row.costMicros, null);
  assert.equal(row.costUnknown, true);
});

test("a measured zero cost is not collapsed into 'unknown'", async () => {
  reply({ data: [{ ...FULL_ROW, cost_micros: 0, cost_unknown: false }] });
  const [row] = await fetchConsoleUsageRecords();
  assert.equal(row.costMicros, 0);
  assert.equal(row.costUnknown, false);
});

test("fields the server omitted stay null instead of being invented", async () => {
  reply({ data: [{ id: "usage_record:2" }] });
  const [row] = await fetchConsoleUsageRecords();
  assert.deepEqual(row, {
    id: "usage_record:2",
    at: null,
    runId: null,
    provider: null,
    model: null,
    inputTokens: null,
    outputTokens: null,
    costMicros: null,
    costUnknown: true,
  });
});

test("a genuinely empty list is [] and a failed read rejects", async () => {
  reply({ data: [] });
  assert.deepEqual(await fetchConsoleUsageRecords(), []);

  fail("HTTP 500 usage unavailable");
  await assert.rejects(fetchConsoleUsageRecords(), /500/);
});

/* ══ the Usage view ══════════════════════════════════════════════════════ */

const view = () => read("../../src/components/sections/DashboardSection.tsx");

test("the Usage view renders a record table under the aggregate dashboard", () => {
  const src = view();
  assert.match(src, /fetchConsoleUsageRecords/);
  assert.match(src, /UsageRecordRow/);
  assert.match(src, /<UsageRecordsTable\s*\/>/);
  assert.match(src, /<table/);
  for (const header of ["When", "Model", "Provider", "Run", "Tokens in", "Tokens out", "Cost"]) {
    assert.match(src, new RegExp(`>${header}<`), `missing ${header} column`);
  }
});

test("the record table paginates instead of dumping every row", () => {
  const src = view();
  assert.match(src, /USAGE_PAGE_SIZE/);
  assert.match(src, /const \[page, setPage\]/);
  assert.match(src, /rows\.slice\(/);
  assert.match(src, />\s*Prev\s*</);
  assert.match(src, />\s*Next\s*</);
});

test("the record table has honest loading, empty and error states", () => {
  const src = view();
  assert.match(src, /Loading usage records/);
  assert.match(src, /No usage records yet/);
  assert.match(src, /<ErrorBox/);
  assert.match(src, /setError\(errMsg\(e\)\)/);
  assert.match(
    src,
    /setRows\(null\)/,
    "a failed read must clear the rows, not render them as empty",
  );
});

test("cost cells convert micros with the shared formatter and never fake a zero", () => {
  const src = view();
  assert.match(src, /formatCost/);
  assert.match(src, /1_000_000/);
  assert.match(src, /unpriced/);
  assert.doesNotMatch(src, /costMicros\s*\?\?\s*0/);
  assert.doesNotMatch(src, /cost_micros\s*\?\?\s*0/);
});
