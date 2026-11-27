// Render every workspace view through the running Next.js UI.
//
// For each id in `frontend/src/lib/workspace-view.ts`, fetch
// `/?view=<id>` and report the status, the response size, and whether the page
// still shows the loading skeleton or a Next.js error page. Node port of
// `scripts/sweep_views.py`, which needs a Python interpreter this host does not
// have.
import { readFileSync } from "node:fs";
import { devUiUrl } from "./phoenix-dev-url.mjs";

const UI = devUiUrl();
const source = readFileSync("frontend/src/lib/workspace-view.ts", "utf8");
const block = source.slice(
  source.indexOf("export const WORKSPACE_VIEW_IDS"),
  source.indexOf("] as const"),
);
const views = [...block.matchAll(/^\s*"([a-z][a-z-]*)",?\s*$/gm)].map((m) => m[1]);

async function check(view) {
  const url = `${UI}/?view=${view}`;
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(90_000) });
    const body = await response.text();
    const notes = [];
    if (response.status !== 200) notes.push("non-200");
    if (body.includes("data-view-fallback") || body.includes("Loading workspace")) notes.push("skeleton");
    if (body.includes("Application error") || body.includes("Internal Server Error")) notes.push("app-error");
    return { view, status: response.status, bytes: body.length, note: notes.join(",") };
  } catch (error) {
    return { view, status: 0, bytes: 0, note: String(error) };
  }
}

const rows = [];
for (let index = 0; index < views.length; index += 4) {
  rows.push(...(await Promise.all(views.slice(index, index + 4).map(check))));
}

const problems = rows.filter((row) => row.status !== 200 || row.note);
console.log(`views checked: ${rows.length}   problems: ${problems.length}\n`);
for (const row of rows) {
  const mark = row.status !== 200 || row.note ? "FAIL" : "ok  ";
  console.log(`${mark} ${row.view.padEnd(20)} ${String(row.status).padEnd(4)} ${String(row.bytes).padStart(8)}  ${row.note}`);
}
process.exitCode = problems.length ? 1 : 0;
