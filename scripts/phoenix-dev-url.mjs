// Shared dev-UI URL resolution for the Node QA scripts. Mirrors the Rust
// endpoint resolver: config/endpoints.json is the source of truth and the
// PHOENIX_* variables are layered on top. UI_URL / PHOENIX_DEV_UI_URL are the
// explicit escape hatches for an operator who runs the relay elsewhere.
import { readFileSync } from "node:fs";

export function devUiUrl() {
  const explicit = process.env.UI_URL || process.env.PHOENIX_DEV_UI_URL;
  if (explicit) return explicit.replace(/\/$/, "");

  let endpoints;
  try {
    endpoints = JSON.parse(
      readFileSync(new URL("../config/endpoints.json", import.meta.url), "utf8"),
    );
  } catch (error) {
    throw new Error(`Cannot read config/endpoints.json: ${error.message}`);
  }
  const host = process.env.PHOENIX_HOST || endpoints.host;
  const port = Number(process.env.PHOENIX_DEV_UI_PORT || endpoints.dev_ui);
  if (!host || !Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error("Invalid Phoenix dev UI host/port; check config/endpoints.json and PHOENIX_* overrides");
  }
  return `http://${host}:${port}`;
}
