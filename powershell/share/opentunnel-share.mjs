#!/usr/bin/env node
/**
 * Optional OpenTunnel (anomalyco/opentunnel.xyz) share helper.
 * Uses the official @opentunnel/client SDK (works on Windows/Node/Bun).
 * Does NOT modify Phoenix code or config.
 *
 * Env vars (all optional):
 *   PHOENIX_SHARE_PORT      - local port (default from config/endpoints.json)
 *   PHOENIX_SHARE_HOST      - local host (default from config/endpoints.json)
 *   OPENTUNNEL_ROUTE_NAME   - route name (default: phoenix; use 'random' for random)
 *   OPENTUNNEL_API          - custom OpenTunnel API URL (default from opentunnel.defaults.json)
 *   PHOENIX_SHARE_LOCAL_URL - full local URL override (host:port extracted not required)
 */

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { create } from "@opentunnel/client";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(scriptDir, "..", "..");
const endpoints = JSON.parse(readFileSync(resolve(repoRoot, "config", "endpoints.json"), "utf8"));
const opentunnelDefaults = JSON.parse(readFileSync(resolve(scriptDir, "opentunnel.defaults.json"), "utf8"));
const defaultApi = String(opentunnelDefaults.defaultApi || "").trim();
if (!defaultApi) {
  console.error("[opentunnel] Missing defaultApi in opentunnel.defaults.json");
  process.exit(1);
}
const port = process.env.PHOENIX_SHARE_PORT || process.env.PHOENIX_PORT || String(endpoints.phoenix);
const host = process.env.PHOENIX_SHARE_HOST || process.env.PHOENIX_HOST || String(endpoints.host);
const routeNameEnv = process.env.OPENTUNNEL_ROUTE_NAME;
const routeName = !routeNameEnv || routeNameEnv === "" ? "phoenix" : routeNameEnv === "random" ? undefined : routeNameEnv;
const api = process.env.OPENTUNNEL_API || defaultApi;

const target = `${host}:${port}`;
const routes = routeName ? { [routeName]: target } : { app: target };

console.log(`[opentunnel] local target: http://${target}`);
console.log(`[opentunnel] provider: ${api}`);
console.log(`[opentunnel] route: ${routeName || "(random)"}`);
console.log(`[opentunnel] connecting... (Ctrl+C to stop)`);

const client = create(api ? { api } : {});
let connection;
try {
  connection = await client.tunnel.connect({
    routes,
    onEvent: (event) => {
      if (event?.type === "route-conflict") {
        console.warn("[opentunnel] route conflict:", JSON.stringify(event));
      } else if (event?.type) {
        console.log(`[opentunnel] event: ${event.type}`);
      }
    },
  });
} catch (err) {
  console.error("[opentunnel] failed to connect:", err?.message || err);
  process.exit(1);
}

const urls = connection.urls || {};
for (const [name, url] of Object.entries(urls)) {
  console.log(`[opentunnel] PUBLIC URL (${name}): ${url}`);
}
if (Object.keys(urls).length === 0) {
  console.log("[opentunnel] connected, but no URLs returned. Check connection object.");
  console.log(JSON.stringify(connection, null, 2));
}
console.log("[opentunnel] tunnel is live. Share the PUBLIC URL above. Press Ctrl+C to stop.");

const shutdown = async () => {
  console.log("\n[opentunnel] shutting down...");
  try { await connection.close(); } catch {}
  process.exit(0);
};
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);

// Keep process alive and log future events.
try {
  for await (const event of connection.events) {
    if (event?.type) console.log(`[opentunnel] event: ${event.type}`);
  }
} catch (err) {
  if (err?.name !== "AbortError") {
    console.error("[opentunnel] connection ended:", err?.message || err);
    process.exit(1);
  }
}
