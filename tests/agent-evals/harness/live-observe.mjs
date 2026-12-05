// Live observation bridge: turns a real HTTP response into a case --input object.
// No embedded DB, no model calls, no rewriting of observations to force a PASS.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

export function findCase(caseId, root = "tests/agent-evals/cases") {
  const wanted = caseId.endsWith(".json") ? caseId : `${caseId}.json`;
  let found = null;
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name === wanted) found = full;
    }
  };
  walk(root);
  if (!found) throw new Error(`case not found: ${caseId}`);
  return JSON.parse(fs.readFileSync(found, "utf8"));
}

export function observationFromResponse(caseObject, status, body) {
  const rowPath = caseObject.observation?.row_path ?? "data";
  const rows = rowPath.split(".").reduce((value, key) => value?.[key], body);
  const isArray = Array.isArray(rows);
  const rowCount = isArray ? rows.length : -1;
  return {
    response: {
      status,
      shape_ok: isArray,
      row_count: rowCount,
    },
    guard: {
      error_500_count: status >= 500 ? 1 : 0,
      // An empty success is only an error when the case expects rows.
      empty_success:
        status >= 200 && status < 300 && isArray && rowCount < (caseObject.observation?.min_rows ?? 1),
    },
  };
}

// Running-gateway base URL. PHOENIX_PROBE_BASE is the explicit escape hatch;
// otherwise derive host/port from config/endpoints.json (the phoenix service
// port, not the dev-UI port scripts/phoenix-dev-url.mjs resolves), layered
// with the same PHOENIX_HOST / PHOENIX_PORT overrides Phoenix.Config.ps1
// applies. No endpoint literal is baked into this harness.
export function probeBaseUrl(env = process.env) {
  if (env.PHOENIX_PROBE_BASE) return env.PHOENIX_PROBE_BASE.replace(/\/$/, "");
  let endpoints;
  try {
    endpoints = JSON.parse(
      fs.readFileSync(new URL("../../../config/endpoints.json", import.meta.url), "utf8"),
    );
  } catch (error) {
    throw new Error(`Cannot read config/endpoints.json: ${error.message}`);
  }
  const host = env.PHOENIX_HOST || endpoints.host;
  const port = Number(env.PHOENIX_PORT || endpoints.phoenix);
  if (!host || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error("Invalid Phoenix host/port; check config/endpoints.json and PHOENIX_* overrides");
  }
  return `http://${host}:${port}`;
}

export async function observeCase(caseObject, baseUrl, fetchImpl = fetch) {
  const endpoint = caseObject.observation?.endpoint;
  if (!endpoint) throw new Error(`case ${caseObject.id} has no observation.endpoint`);
  const response = await fetchImpl(new URL(endpoint, baseUrl), {
    signal: AbortSignal.timeout(8000),
  });
  let body;
  try { body = await response.json(); } catch { body = null; }
  return observationFromResponse(caseObject, response.status, body);
}

async function main() {
  const args = process.argv.slice(2);
  const value = (flag) => {
    const index = args.indexOf(flag);
    return index >= 0 ? args[index + 1] : null;
  };
  const caseId = value("--case");
  if (!caseId) {
    console.error("usage: live-observe.mjs --case <id> [--out <file.json>]");
    process.exit(2);
  }
  const base = probeBaseUrl();
  const input = await observeCase(findCase(caseId), base);
  const out = value("--out");
  const json = JSON.stringify(input, null, 2);
  if (out) fs.writeFileSync(out, json);
  else console.log(json);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((error) => {
    console.error(`observation failed: ${error.message}`);
    process.exit(1);
  });
}
