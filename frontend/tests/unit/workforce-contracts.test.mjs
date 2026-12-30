// workforce-contracts.test.mjs - the Workforce client against the Rust routes.
//
// Each case pins a wire contract that used to be read through the old Gateway
// shape, so the client rendered a crash or an invented zero instead of the
// server's answer:
//   - GET  /api/ops/advice        {data:[{severity, advice}]}
//   - GET  /api/skills/curator    {tiers:[...], recent:[...]}
//   - POST /api/skills/curator/run {observed, promoted} (real tier writes)
//   - GET  /api/skills/usage      {data:[{skill_name, count, last_used_at}]}
//
// Pure Node test: transpiles the real http.ts + workforce.ts and rewires the
// relative import to a data: URL stub - no server, no browser.
import assert from "node:assert/strict";
import test from "node:test";
import { createInlineTestModuleTools } from "../support/test-modules.mjs";

const { dataUrl: toDataUrl, read, transpile } = createInlineTestModuleTools(import.meta.url);

/* ── Stub: http backed by a queue of canned answers ─────────────────────── */
const httpStub = `
export const calls = [];
let queue = [];
export function setResponses(responses) { queue = [...responses]; calls.length = 0; }
export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const key of keys) {
    if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
  }
  return [];
}
function next(path) {
  if (queue.length === 0) throw new Error("no canned response queued for " + path);
  const answer = queue.shift();
  if (answer && answer.error) throw answer.error;
  return answer;
}
export async function get(path) {
  calls.push({ path, method: "GET" });
  return next(path);
}
export async function send(path, method, body) {
  calls.push({ path, method, body });
  return next(path);
}
`;
const httpUrl = toDataUrl(httpStub);
const endpointsUrl = toDataUrl(transpile(read("../../src/lib/phoenix/endpoints.ts")));

let workforceCode = transpile(read("../../src/lib/workforce.ts"));
workforceCode = workforceCode.replace(/from\s+"\.\/http"/g, `from "${httpUrl}"`);
workforceCode = workforceCode.replace(/from\s+"\.\/phoenix\/endpoints"/g, `from "${endpointsUrl}"`);
assert.equal(workforceCode.includes('"./http"'), false, "workforce.ts http specifier survived");
assert.equal(
  workforceCode.includes('"./phoenix/endpoints"'),
  false,
  "workforce.ts endpoints specifier survived",
);

const workforce = await import(toDataUrl(workforceCode));
const http = await import(httpUrl);

/* ── GET /api/ops/advice ─────────────────────────────────────────────────── */

test("fetchOpsAdvice maps the route's {data:[{severity, advice}]} rows", async () => {
  http.setResponses([
    {
      data: [
        { severity: "warning", advice: "no model is configured; runs will fail" },
        { severity: "info", advice: "2 notification(s) need attention" },
      ],
    },
  ]);
  const rows = await workforce.fetchOpsAdvice();
  assert.equal(http.calls[0].path, "/ops/advice?current_workers=1");
  assert.equal(http.calls[0].method, "GET");
  assert.deepEqual(rows, [
    { severity: "warning", advice: "no model is configured; runs will fail" },
    { severity: "info", advice: "2 notification(s) need attention" },
  ]);
});

test("an advice row missing its fields keeps honest nulls instead of invented text", async () => {
  http.setResponses([{ data: [{}] }]);
  assert.deepEqual(await workforce.fetchOpsAdvice(4), [{ severity: null, advice: null }]);
  assert.equal(http.calls[0].path, "/ops/advice?current_workers=4");
});

test("the Insights panel renders the mapped rows and never maps an absent reasons list", () => {
  const section = read("../../src/components/sections/WorkforceSection.tsx");
  const insights = section.slice(
    section.indexOf("function InsightsTab"),
    section.indexOf("function WarRoomTab"),
  );
  assert.doesNotMatch(
    insights,
    /\.reasons\.map/,
    "the old reasons list was never sent by the route",
  );
  assert.doesNotMatch(
    insights,
    /max_workers|model_class/,
    "worker-policy fields the route never sends are not rendered",
  );
  assert.match(
    insights,
    /advice\.data\.map\(/,
    "the real severity/advice rows are the ones rendered",
  );
  assert.match(insights, /row\.severity \?\? "severity not reported"/);
  assert.match(insights, /row\.advice \?\? "advice text not reported"/);
});

/* ── GET /api/skills/curator ─────────────────────────────────────────────── */

test("fetchCuratorReport reads the {tiers, recent} envelope", async () => {
  http.setResponses([
    {
      tiers: [
        {
          skill_name: "research",
          tier: "loadable",
          reason: "used 4 times",
          promoted_at: null,
          updated_at: "2026-12-17T00:00:00Z",
        },
      ],
      recent: [
        {
          id: "scur_1",
          action: "run",
          skill_name: null,
          detail: { observed: 3, promoted: 1 },
          created_at: "2026-12-17T01:00:00Z",
        },
      ],
    },
  ]);
  const report = await workforce.fetchCuratorReport();
  assert.equal(http.calls[0].path, "/skills/curator");
  assert.deepEqual(report.tiers, [
    {
      skill_name: "research",
      tier: "loadable",
      reason: "used 4 times",
      promoted_at: null,
      updated_at: "2026-12-17T00:00:00Z",
    },
  ]);
  assert.equal(report.recent.length, 1);
  assert.equal(report.recent[0].action, "run");
  assert.deepEqual(report.recent[0].detail, { observed: 3, promoted: 1 });
});

test("a missing curator envelope is an empty report, not a fabricated run", async () => {
  http.setResponses([{}]);
  assert.deepEqual(await workforce.fetchCuratorReport(), { tiers: [], recent: [] });
});

test("curatorCounts reads {observed, promoted} from a run answer or a log detail", () => {
  assert.deepEqual(workforce.curatorCounts({ observed: 5, promoted: 2 }), {
    observed: 5,
    promoted: 2,
  });
  assert.deepEqual(workforce.curatorCounts({ detail: "not an object" }), {
    observed: null,
    promoted: null,
  });
});

/* ── POST /api/skills/curator/run ────────────────────────────────────────── */

// The Rust handler ignores the body and every query flag and always writes
// tiers (`set_skill_tier`). A client that sends dry_run=true and prints "Dry
// run" is claiming a mode the route does not have.
test("runCurator sends no ignored dry-run flag and reports the real {observed, promoted}", async () => {
  http.setResponses([{ observed: 3, promoted: 1 }]);
  const result = await workforce.runCurator();
  assert.equal(http.calls[0].path, "/skills/curator/run");
  assert.equal(http.calls[0].method, "POST");
  assert.deepEqual(http.calls[0].body, {});
  assert.deepEqual(result, { observed: 3, promoted: 1 });
});

test("the curator panel labels the pass as a real tier write, not a dry run", () => {
  const section = read("../../src/components/sections/WorkforceSection.tsx");
  const curator = section.slice(
    section.indexOf("function CuratorTab"),
    section.indexOf("function AutomationTab"),
  );
  assert.doesNotMatch(curator, /Dry run/);
  assert.doesNotMatch(curator, /dry-run|dryRun/i, "no dry-run claim survives in the panel");
  assert.match(curator, /Run curator pass/);
  assert.match(curator, /changes skill tiers/i, "the action says what it does");
  assert.match(curator, /observed \$\{/, "the pass renders the server's observed count");
  assert.match(curator, /promoted \$\{/, "the pass renders the server's promoted count");
});

/* ── GET /api/skills/tiers ───────────────────────────────────────────────── */

test("fetchSkillTiers reads the route's {data} envelope", async () => {
  http.setResponses([
    {
      data: [
        { skill_name: "research", tier: "loadable" },
        { skill_name: "writing", tier: "probation" },
      ],
    },
  ]);
  const rows = await workforce.fetchSkillTiers();
  assert.equal(http.calls[0].path, "/skills/tiers");
  assert.equal(http.calls[0].method, "GET");
  assert.deepEqual(rows, [
    { skill_name: "research", tier: "loadable" },
    { skill_name: "writing", tier: "probation" },
  ]);
});

test("a missing tiers envelope is an empty list, not an invented row", async () => {
  http.setResponses([{}]);
  assert.deepEqual(await workforce.fetchSkillTiers(), []);
});

/* ── GET /api/skills/usage ───────────────────────────────────────────────── */

test("fetchSkillUsage reads the {data} envelope and the real row keys", async () => {
  http.setResponses([
    {
      data: [
        { skill_name: "research", count: 4, last_used_at: "2026-12-17T00:00:00Z" },
        { skill_name: "writing", count: 0, last_used_at: null },
      ],
    },
  ]);
  const rows = await workforce.fetchSkillUsage();
  assert.equal(http.calls[0].path, "/skills/usage");
  assert.deepEqual(rows, [
    { skill_name: "research", count: 4, last_used_at: "2026-12-17T00:00:00Z" },
    { skill_name: "writing", count: 0, last_used_at: null },
  ]);
});

test("the usage panel renders skill_name/count, not the old name/uses/created_by keys", () => {
  const section = read("../../src/components/sections/WorkforceSection.tsx");
  const curator = section.slice(
    section.indexOf("function CuratorTab"),
    section.indexOf("function AutomationTab"),
  );
  assert.match(curator, /u\.skill_name/);
  assert.match(curator, /u\.count/);
  assert.doesNotMatch(curator, /u\.uses/);
  assert.doesNotMatch(curator, /u\.created_by/);
});
