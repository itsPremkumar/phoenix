// Exercise the frontend's API paths through the running relay.
//
// Reads the path literals the UI's clients use (the same input as
// `frontend/scripts/phoenix-coverage.mjs`), substitutes real ids obtained
// from the running ledger, and reports every non-2xx answer. A `501` is a route
// the relay cannot bridge; a `5xx` is a translation or handler failure; a `404`
// is a path mismatch. `405` is expected for a write-only route probed with GET
// and is reported separately rather than counted as a failure.
import { readFileSync } from "node:fs";
import { devUiUrl } from "./phoenix-dev-url.mjs";

const UI = `${devUiUrl()}/api`;
const reportPath = process.argv[2] || "frontend/phoenix-coverage-report.json";
const report = JSON.parse(readFileSync(reportPath, "utf8").replace(/^\uFEFF/, ""));
const rows = report.report || report.routes || [];

async function get(path, timeout = 60_000) {
  try {
    const response = await fetch(UI + path, {
      headers: { Accept: "application/json" },
      signal: AbortSignal.timeout(timeout),
    });
    const text = await response.text();
    return { status: response.status, body: text.slice(0, 300) };
  } catch (error) {
    return { status: 0, body: String(error) };
  }
}

function first(value) {
  if (Array.isArray(value)) return value[0] ?? null;
  if (value && typeof value === "object") {
    for (const key of ["items", "threads", "projects", "bots", "companies", "groups", "scopes", "tasks", "runs", "facts", "skills", "agents"]) {
      if (Array.isArray(value[key])) return value[key][0] ?? null;
    }
  }
  return null;
}

async function sampleFull(path) {
  try {
    const response = await fetch(UI + path, { signal: AbortSignal.timeout(30_000) });
    if (response.status !== 200) return null;
    return first(await response.json());
  } catch {
    return null;
  }
}

const thread = await sampleFull("/threads?limit=1");
const project = await sampleFull("/projects");
const bot = await sampleFull("/bots");
const company = await sampleFull("/companies");
const group = await sampleFull("/groups");
const scope = await sampleFull("/completion/scopes?limit=1");
const task = await sampleFull("/kanban/tasks");
const run = await sampleFull("/runs?limit=1");
const agent = await sampleFull("/agents");
const fact = await sampleFull("/memory/facts?limit=1");

const ids = {
  thread: thread?.thread_id || thread?.id || thread?.threadId,
  project: project?.id || project?.project_id,
  bot: bot?.name || bot?.id,
  company: company?.id,
  group: group?.id || group?.groupId,
  scope: scope?.scope_id || scope?.id,
  task: task?.id || task?.task_id,
  run: run?.id || run?.run_id,
  agent: agent?.id || agent?.agent_id || agent?.name,
  fact: fact?.id || fact?.fact_id,
};
console.log("sample ids:", ids);

// Which sample a `{}` in a path should use, by the segment before it.
function substitute(path) {
  const parts = path.split("/");
  for (let index = 0; index < parts.length; index += 1) {
    if (!parts[index].includes("{}")) continue;
    const before = parts[index - 1] || "";
    let value = ids.thread;
    if (/^(projects?)$/.test(before)) value = ids.project;
    else if (/^(bots?)$/.test(before)) value = ids.bot;
    else if (/^(companies?)$/.test(before)) value = ids.company;
    else if (/^(groups?)$/.test(before)) value = ids.group;
    else if (/^(scopes?)$/.test(before)) value = ids.scope;
    else if (/^(tasks?|cards?)$/.test(before)) value = ids.task;
    else if (/^(runs?)$/.test(before)) value = ids.run;
    else if (/^(agents?)$/.test(before)) value = ids.agent;
    else if (/^(facts?|memories?)$/.test(before)) value = ids.fact;
    else if (/^(threads?)$/.test(before)) value = ids.thread;
    if (!value) return null;
    parts[index] = parts[index].replace(/\{\}/g, encodeURIComponent(value));
  }
  return parts.join("/");
}

const seen = new Set();
const results = [];
for (const row of rows) {
  if (row.state === "unavailable") continue;
  const resolved = (row.resolved || row.alpha || "").replace(/^\/api/, "");
  const path = substitute(resolved);
  if (!path || seen.has(path)) continue;
  seen.add(path);
  results.push({ path, ...(await get(path)) });
}

const failures = results.filter((row) => row.status === 0 || (row.status >= 400 && row.status !== 405));
const writes = results.filter((row) => row.status === 405);
const ok = results.filter((row) => row.status >= 200 && row.status < 300);

console.log(`probed ${results.length}   ok ${ok.length}   write-only(405) ${writes.length}   failures ${failures.length}\n`);
const byStatus = {};
for (const row of failures) (byStatus[row.status] ||= []).push(row);
for (const status of Object.keys(byStatus).sort()) {
  console.log(`## HTTP ${status} (${byStatus[status].length})`);
  for (const row of byStatus[status]) {
    console.log(`  ${row.path}\n    ${row.body.replace(/\s+/g, " ").slice(0, 240)}`);
  }
  console.log("");
}
process.exitCode = failures.length ? 1 : 0;
