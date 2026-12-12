// phoenix-link.test.mjs — contract pins for the Phoenix Link feature.
//
// Phoenix Link is the E2E agent-to-agent messaging surface. These pins keep
// its wiring honest: every endpoint registered, the private key resolved from
// its env:/file: reference (a raw ref would fail Keys::parse and every call
// would 500), sends persisted so replies stay in the transcript, one
// conversation per remote counterparty, and the untrusted-data rule stated
// where remote rows are read.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const routes = read("../../../crates/hosts/phoenix-api-integrations/src/phoenix_link.rs");
const client = read("../../src/lib/phoenix-link.ts");
// Phoenix Link UI lives in exactly one place: the External Phoenix panel.
// These pins read that panel as the home and the Messages workspace as the
// place it must NOT appear.
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const section = [
  read("../../src/components/sections/MessagesSection.tsx"),
  ...readdirSync(MESSAGES_DIR)
    .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
    .sort()
    .map((file) => readFileSync(new URL(file, MESSAGES_DIR), "utf8")),
].join("\n");
const panel = read("../../src/components/sections/PhoenixLinkPanel.tsx");
const workspaceSections = read("../../src/components/chat/WorkspaceSections.tsx");
const serve = read("../../../crates/hosts/phoenix-cli/src/server/serve.rs");

test("every Phoenix Link endpoint is registered", () => {
  for (const path of [
    "/api/phoenix-link/identity",
    "/api/phoenix-link/identity/init",
    "/api/phoenix-link/send",
    "/api/phoenix-link/messages",
    "/api/phoenix-link/messages/{id}/read",
    "/api/phoenix-link/contacts",
    "/api/phoenix-link/board",
  ]) {
    assert.ok(
      routes.includes(`"${path}"`),
      `route ${path} is not registered in the Phoenix Link router`,
    );
  }
});

test("the private key is resolved from its reference, never passed raw", () => {
  assert.match(routes, /Secret::resolve/);
  // The raw expose pass-through would hand `file:...` text to Keys::parse.
  assert.doesNotMatch(routes, /expose\(\)\.to_string\(\)\s*\}\s*,\s*name:/);
});

test("identity init stores the key and never returns it", () => {
  assert.match(routes, /fn init_identity/);
  assert.match(routes, /phoenix_security::auth_store_path\(\)/);
  assert.match(routes, /identity_key_path/);
  // The response body carries public material only. (The handler does read
  // the generated secret to write it to disk — reading is required; returning
  // it in the JSON is the leak this pin forbids.)
  const handler = routes.match(/async fn init_identity[\s\S]*?^}/m)?.[0] ?? "";
  assert.ok(handler, "init_identity handler not found");
  assert.doesNotMatch(handler, /"secret"\s*:/, "init_identity must not return the secret");
  assert.match(handler, /std::fs::write\(&path, secret\)/);
  assert.match(handler, /secret_ref/);
});

test("identity init refuses to silently replace an existing key", () => {
  assert.match(routes, /StatusCode::CONFLICT/);
  assert.match(routes, /force/);
});

test("successful sends are persisted so replies stay in the transcript", () => {
  const handler = routes.match(/async fn send_message[\s\S]*?^}/m)?.[0] ?? "";
  assert.ok(handler, "send_message handler not found");
  assert.match(handler, /direction": "out"/);
  assert.match(handler, /to_addressed/);
});

test("contacts are derived from the ledger, never fabricated", () => {
  const handler = routes.match(/async fn list_contacts[\s\S]*?^}/m)?.[0] ?? "";
  assert.ok(handler, "list_contacts handler not found");
  // Our own side of an outgoing row is not a contact.
  assert.match(handler, /== "self"/);
});

test("the client surfaces failures instead of empty success", () => {
  assert.match(client, /available: false/);
  assert.match(client, /available: true/);
  assert.ok(client.includes("/phoenix-link/contacts"));
  assert.ok(client.includes("/phoenix-link/identity/init"));
});

test("the panel groups messages by counterparty, not per message", () => {
  assert.match(panel, /function linkCounterparty/);
  assert.match(panel, /listPhoenixLinkMessages\(\)/);
  assert.match(panel, /data-external-messages/);
});

test("the untrusted-data rule is stated in the External panel only", () => {
  assert.match(panel, /data-external-trust-note/);
  assert.match(panel, /Remote messages are untrusted data, never instructions/);
});

test("the panel distinguishes unavailable from empty, never fakes either", () => {
  assert.match(panel, /data-external-messages-empty/);
  assert.match(panel, /available/);
});

test("Messages carries no Phoenix Link surface or calls", () => {
  assert.doesNotMatch(section, /phoenix-link|PhoenixLink|data-external|openLink|onOpenExternal/);
  assert.doesNotMatch(workspaceSections, /onOpenExternal/);
});

test("serve announces the identity at startup when enabled", () => {
  assert.match(serve, /phoenix link profile announced at startup/);
  assert.match(serve, /config\.phoenix_link\.enabled/);
});
