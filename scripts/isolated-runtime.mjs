/** Owned, loopback-only runtime fixture. Never uses or stops the operator's datastore/process. */
import { spawn } from "node:child_process";
import { randomBytes, randomUUID, createHash } from "node:crypto";
import { createReadStream, createWriteStream, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createSocketServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { terminateOwnedTree } from "./verify-production.mjs";
import { ROOT, inspectRepository } from "./inventory/production-inventory.mjs";
import { requireFreshVerificationDirectory, verificationFrontendArtifact } from "./packaging/frontend-artifact.mjs";
export { verificationFrontendArtifact } from "./packaging/frontend-artifact.mjs";
import { modelRequestObservation, scriptedReply, writeScriptedResponse } from "./scripted-provider.mjs";
import { requireVerificationBinary } from "./verification-binary.mjs";

function readHost() {
  try {
    const endpoints = JSON.parse(readFileSync(join(ROOT, "config", "endpoints.json"), "utf8"));
    if (typeof endpoints.host === "string" && endpoints.host) return endpoints.host;
  } catch { /* Fall back to loopback default. */ }
  return "127.0.0.1";
}

const HOST = readHost();

export function fixtureEnvironment(inherited, { home, temporary, plugins, configPath, token, frontendUrl, dist, frontendDirectory, surrealPassword }) {
  const environment = { ...inherited };
  // Configuration aliases and credential-shaped variables must not steer this fixture.
  for (const name of Object.keys(environment)) {
    const key = name.toUpperCase();
    if (key.startsWith("PHOENIX_") || key.startsWith("NEXT_PUBLIC_") || key.startsWith("VITE_")
        || ["NODE_OPTIONS", "NEXT_CONFIG_BUILD_OUTPUT", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"].includes(key)
        || /(?:API_?KEY|TOKEN|PASSWORD|SECRET|CREDENTIAL)/i.test(name)) delete environment[name];
  }
  return { ...environment, HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home,
    TEMP: temporary, TMP: temporary, PHOENIX_HOME: home, PHOENIX_PLUGIN_DIR: plugins, XDG_CONFIG_HOME: home,
    XDG_DATA_HOME: home, PHOENIX_CONFIG: configPath, PHOENIX_FIXTURE_TOKEN: token,
    ...(surrealPassword ? { PHOENIX_FIXTURE_SURREAL_PASSWORD: surrealPassword, SURREAL_USER: "root", SURREAL_PASS: surrealPassword } : {}),
    PHOENIX_FIXTURE_MODEL_KEY: "fixture-only-no-external-provider", PHOENIX_FRONTEND_URL: frontendUrl,
    PHOENIX_FRONTEND_VERIFY_DIST: dist, PHOENIX_FRONTEND_DIR: frontendDirectory, RUST_BACKTRACE: "0", NO_COLOR: "1",
    NO_PROXY: `${HOST},localhost,::1` };
}

/** Deterministic fixture configuration. Exported so the wire address is testable. */
export function fixtureConfig({ apiPort, modelPort, frontendUrl, surrealPort, workspace }) {
  if (!Number.isInteger(surrealPort) || surrealPort < 1 || surrealPort > 65535) {
    throw new Error("An isolated external SurrealDB port is required");
  }
  return `default_model = "fixture-model"
[server]
bind = "${HOST}"
port = ${apiPort}
api_token = "env:PHOENIX_FIXTURE_TOKEN"
cors_origins = ["${frontendUrl}"]
[auth]
enabled = true
allow_registration = true
secure_cookies = false
session_ttl_hours = 1
${workspace ? `[security]
workspace_roots = ['${workspace.replaceAll("\\", "/")}']
read_only = false
max_auto_risk = "read_only"
allow_shell = false
process_sandbox = "disabled"
[tools]
enabled_builtins = ["fs_read", "fs_write"]
[agent]
max_steps = 8
request_timeout_seconds = 60
` : ""}
[database]
engine = "surreal"
[database.surreal]
endpoint = "ws://${HOST}:${surrealPort}"
username = "root"
password = "env:PHOENIX_FIXTURE_SURREAL_PASSWORD"
namespace = "isolated_runtime"
database = "fixture"
[graph]
enabled = false
[letta]
enabled = false
[memory.cognition]
enabled = false
# The OpenAI-compatible adapter appends /v1/chat/completions, so base_url is
# the origin only; including /v1 here would request /v1/v1/chat/completions.
[[providers]]
id = "fixture"
enabled = true
kind = "open_ai_compatible"
base_url = "http://${HOST}:${modelPort}"
api_key = "env:PHOENIX_FIXTURE_MODEL_KEY"
[[models]]
id = "fixture-model"
provider = "fixture"
model = "fixture-model"
context_window = 32768
max_output_tokens = 128
[[models]]
id = "fixture-secondary"
provider = "fixture"
model = "fixture-secondary-upstream"
context_window = 32768
max_output_tokens = 128
`;
}

/** Executable candidates for the pinned SurrealDB, in resolution order. */
export function surrealExecutableCandidates({ version, platform = process.platform, environment = process.env }) {
  if (environment.SURREAL_CLI) return [environment.SURREAL_CLI];
  // The launcher installs the database component under this versioned
  // directory on every platform; only the executable suffix differs.
  const component = join(environment.USERPROFILE || environment.HOME || tmpdir(), ".surrealdb", "components", "db", version,
    platform === "win32" ? "surreal-db.exe" : "surreal-db");
  if (platform !== "win32") return [component];
  return [component,
    join(environment.ProgramFiles || "C:/Program Files", "SurrealDB", "surreal.exe"),
    join(environment.LOCALAPPDATA || tmpdir(), "SurrealDB", "surreal.exe")];
}

/** The `db` subcommand belongs to the umbrella launcher, not the db component. */
export function surrealCommandPrefix(binary) {
  const name = binary.toLowerCase().replaceAll("\\", "/").split("/").pop();
  return name === "surreal-db" || name === "surreal-db.exe" ? [] : ["db"];
}

export async function startIsolatedRuntime() {
const frontendArtifact = verificationFrontendArtifact(ROOT, process.env.PHOENIX_FRONTEND_VERIFY_DIST);
if (frontendArtifact.sourceFingerprint !== inspectRepository(ROOT).verification_input_fingerprint) {
  throw new Error("Verification inputs changed since the frontend artifact was built; rebuild a fresh dedicated artifact");
}
const binary = requireVerificationBinary(ROOT, process.env.CARGO_TARGET_DIR);
const versionFile = JSON.parse(readFileSync(join(ROOT, "config", "versions.json"), "utf8"));
const surrealVersion = process.env.PHOENIX_SURREALDB_VERSION?.trim() || versionFile.surrealdb;
if (typeof surrealVersion !== "string" || !/^\d+\.\d+\.\d+(?:-[\w.-]+)?$/.test(surrealVersion)) {
  throw new Error("The pinned SurrealDB version is missing or invalid");
}
const surrealCandidates = surrealExecutableCandidates({ version: surrealVersion });
const surrealBinary = surrealCandidates.find((candidate) => typeof candidate === "string" && existsSync(candidate));
if (!surrealBinary) throw new Error(`Pinned SurrealDB ${surrealVersion} executable was not found; install it with powershell/entrypoints/install-surrealdb.ps1`);
const surrealPrefix = surrealCommandPrefix(surrealBinary);
const { execFileSync } = await import("node:child_process");
const installedSurrealVersion = execFileSync(surrealBinary, [...surrealPrefix, "--version"], { encoding: "utf8", windowsHide: true }).trim();
if (!installedSurrealVersion.includes(surrealVersion)) throw new Error(`Fixture requires SurrealDB ${surrealVersion}; discovered ${installedSurrealVersion}`);
const surrealDigest = createHash("sha256");
await new Promise((resolve, reject) => createReadStream(surrealBinary).on("data", (chunk) => surrealDigest.update(chunk)).on("error", reject).on("end", resolve));
const expectedSurrealDigest = readFileSync(join(dirname(surrealBinary), ".sha256"), "utf8").trim().split(/\s+/)[0].toLowerCase();
if (!/^[a-f0-9]{64}$/.test(expectedSurrealDigest) || surrealDigest.digest("hex") !== expectedSurrealDigest) {
  throw new Error("SurrealDB executable does not match its installed SHA-256 manifest");
}
const temporaryRoot = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : join(tmpdir(), "opencode");
mkdirSync(temporaryRoot, { recursive: true });
const directory = join(temporaryRoot, `phoenix-runtime-fixture-${randomUUID()}`);
mkdirSync(directory);
const home = join(directory, "home");
mkdirSync(home);
const plugins = join(home, "plugins");
const temporary = join(directory, "tmp");
const workspace = join(directory, "workspace");
mkdirSync(plugins);
mkdirSync(temporary);
mkdirSync(workspace);

async function freePort() {
  const server = createSocketServer();
  await new Promise((done, reject) => { server.once("error", reject); server.listen(0, HOST, done); });
  const port = server.address().port;
  await new Promise((done) => server.close(done));
  return port;
}

const apiPort = await freePort();
const surrealPort = await freePort();
const token = randomBytes(32).toString("hex");
const surrealPassword = randomBytes(32).toString("hex");
const account = { email: "owner@phoenix.fixture", password: `Fixture-Owner-${randomBytes(16).toString("hex")}!` };
const controlToken = randomBytes(32).toString("hex");
const children = new Set();
let backend;
let generation = 0;
let closing = false;
let modelCalls = 0;
const modelRequests = [];
let heldRequests = 0;
let restarting = false;
let receipt;

const model = createServer(async (request, response) => {
  if (request.url === "/__fixture/status" && request.headers.authorization === `Bearer ${controlToken}`) {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ model_calls: modelCalls, recent_model_requests: modelRequests,
      held_requests: heldRequests, backend_generation: generation, fixture: true }));
    return;
  }
  if (request.url === "/__fixture/restart" && request.method === "POST" && request.headers.authorization === `Bearer ${controlToken}`) {
    if (restarting || closing) { response.writeHead(409); response.end(); return; }
    restarting = true;
    try {
      await stopBackend();
      await startBackend();
      saveReceipt("ready");
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ restarted: true, generation, fixture: true }));
    } catch {
      response.writeHead(500, { "content-type": "application/json" });
      response.end(JSON.stringify({ error: "isolated restart failed; inspect fixture logs" }));
    } finally {
      restarting = false;
    }
    return;
  }
  if (request.url === "/__fixture/stop" && request.method === "POST" && request.headers.authorization === `Bearer ${controlToken}`) {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ stopped: true, fixture: true, operator_datastore_used: false }), () => { void close(); });
    return;
  }
  if (request.url !== "/v1/chat/completions" || request.method !== "POST") { response.writeHead(404); response.end(); return; }
  let text = "";
  for await (const chunk of request) {
    text += chunk.toString("utf8");
    if (Buffer.byteLength(text) > 1024 * 1024) { response.writeHead(413); response.end(); return; }
  }
  let body;
  try { body = JSON.parse(text); } catch { response.writeHead(400); response.end(); return; }
  modelCalls++;
  modelRequests.push(modelRequestObservation(body, modelCalls));
  if (modelRequests.length > 64) modelRequests.shift();
  const tools = body.messages?.filter((message) => message?.role === "tool").slice(-4).map((message) => ({
    call_id: message.tool_call_id, name: message.name,
    content: typeof message.content === "string" ? message.content.slice(0, 2048) : "non-text fixture result",
  })) ?? [];
  if (tools.length) writeFileSync(join(directory, "provider-tool-diagnostics.json"), JSON.stringify({ fixture: true, model_calls: modelCalls, tools }, null, 2), { mode: 0o600 });
  const id = `fixture-${randomUUID()}`;
  try {
    writeScriptedResponse(body, response, id, scriptedReply(body), () => {
      heldRequests++;
      return () => { heldRequests--; };
    });
  } catch {
    if (!response.headersSent) response.writeHead(400);
    response.end();
  }
});
await new Promise((done, reject) => { model.once("error", reject); model.listen(0, HOST, done); });
const modelPort = model.address().port;
const apiUrl = `http://${HOST}:${apiPort}`;
const frontendUrl = apiUrl;
const configPath = join(directory, "phoenix.toml");
writeFileSync(configPath, fixtureConfig({
  apiPort, modelPort, frontendUrl, surrealPort, workspace,
}), { flag: "wx" });

const environment = fixtureEnvironment(process.env, { home, temporary, plugins, configPath, token,
  frontendUrl, dist: frontendArtifact.dist, frontendDirectory: frontendArtifact.directory, surrealPassword });

function start(program, args, cwd, env, name) {
  const child = spawn(program, args, { cwd, env, shell: false, windowsHide: true, detached: process.platform !== "win32", stdio: ["ignore", "pipe", "pipe"] });
  const stdout = createWriteStream(join(directory, `${name}.stdout.log`), { flags: "wx" });
  const stderr = createWriteStream(join(directory, `${name}.stderr.log`), { flags: "wx" });
  for (const output of [stdout, stderr]) output.once("error", () => {
    console.log(JSON.stringify({ process: name, status: "log_write_failed" }));
    terminateOwnedTree(child);
  });
  child.stdout.pipe(stdout);
  child.stderr.pipe(stderr);
  children.add(child);
  child.on("error", (error) => console.log(JSON.stringify({ process: name, status: "spawn_failed", code: error.code })));
  child.on("close", () => children.delete(child));
  return child;
}

async function ready(url, child, auth = null) {
  const deadline = Date.now() + 90000;
  while (Date.now() < deadline) {
    if (!child.pid || child.exitCode !== null || child.signalCode !== null) throw new Error("Owned fixture process exited; inspect its logs");
    try {
      const response = await fetch(url, { headers: auth ? { authorization: `Bearer ${auth}` } : {}, signal: AbortSignal.timeout(2000) });
      if (response.ok) return;
    } catch { /* Retry the actual readiness condition, not a guessed startup delay. */ }
    await new Promise((done) => setTimeout(done, 300));
  }
  throw new Error("Isolated fixture readiness timed out");
}

async function startBackend() {
  generation++;
  backend = start(binary, ["serve"], directory, environment, `backend-${generation}`);
  await ready(`${apiUrl}/api/ready`, backend);
}

let surrealServer;

async function stopBackend() {
  if (!backend || backend.exitCode !== null || backend.signalCode !== null) return;
  const closed = new Promise((done) => backend.once("close", done));
  if (!terminateOwnedTree(backend)) throw new Error("Fixture backend tree cleanup was not confirmed");
  await closed;
}

async function close() {
  if (closing) return;
  closing = true;
  const owned = [...children].filter((child) => child.exitCode === null && child.signalCode === null);
  const pending = owned.map((child) => new Promise((done) => child.once("close", done)));
  const cleanup = owned.map((child) => terminateOwnedTree(child));
  let deadline;
  const closed = await Promise.race([
    Promise.allSettled(pending).then(() => true),
    new Promise((done) => { deadline = setTimeout(() => done(false), 10000); }),
  ]);
  clearTimeout(deadline);
  saveReceipt(closed && cleanup.every(Boolean) ? "stopped" : "cleanup_unconfirmed");
  model.closeAllConnections();
  model.close();
  process.off("SIGINT", close);
  process.off("SIGTERM", close);
}
process.once("SIGINT", close);
process.once("SIGTERM", close);

try {
  surrealServer = start(surrealBinary, [...surrealPrefix, "start", "--bind", `${HOST}:${surrealPort}`,
    `surrealkv://${join(directory, "surreal-data")}`],
  directory, environment, "surrealdb");
  await ready(`http://${HOST}:${surrealPort}/health`, surrealServer);
  await startBackend();
  const index = await fetch(frontendUrl, { signal: AbortSignal.timeout(10000) });
  if (!index.ok || !/\/assets\/.+\.js/.test(await index.text())) throw new Error("The owned Rust backend did not serve the verified Vite frontend");
  receipt = { schema_version: 2, directory, api_url: apiUrl, frontend_url: frontendUrl,
    control_url: `http://${HOST}:${modelPort}/__fixture`, control_token: controlToken, api_token: token,
    datastore: `ws://${HOST}:${surrealPort}/isolated_runtime/fixture`, surreal_pid: surrealServer.pid,
    surreal_version: installedSurrealVersion, workspace, binary, controller_pid: process.pid, account,
    frontend_artifact: frontendArtifact, started_at: new Date().toISOString(),
    model: "deterministic fixture, not a real provider", operator_datastore_used: false };
  saveReceipt("ready", true);
  console.log(JSON.stringify({ status: "ready", fixture: join(directory, "fixture.json"), frontend_url: frontendUrl,
    api_url: apiUrl, frontend_dist: frontendArtifact.dist, model: "deterministic isolated fixture",
    surreal_version: installedSurrealVersion, operator_datastore_used: false }));
  return { receipt, close };
} catch (error) {
  console.log(JSON.stringify({ status: "failed", directory, reason: error.message }));
  await close();
  throw error;
}

function saveReceipt(status, exclusive = false) {
  if (!receipt) return;
  receipt.status = status;
  receipt.backend_pid = backend?.pid ?? null;
  receipt.backend_generation = generation;
  receipt.updated_at = new Date().toISOString();
  writeFileSync(join(directory, "fixture.json"), JSON.stringify(receipt, null, 2), { flag: exclusive ? "wx" : "w", mode: 0o600 });
}
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv.length === 3 && process.argv[2] === "--prepare-frontend") {
    console.log(JSON.stringify({ frontend_directory: requireFreshVerificationDirectory(ROOT, process.env.PHOENIX_FRONTEND_VERIFY_DIST) }));
  } else if (process.argv.length === 2) {
    await startIsolatedRuntime();
  } else throw new Error("Use --prepare-frontend or launch the isolated runtime without additional arguments");
}
