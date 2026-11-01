/** Owned, loopback-only runtime fixture. Never uses or stops the operator's datastore/process. */
import { spawn } from "node:child_process";
import { randomBytes, randomUUID } from "node:crypto";
import { createWriteStream, existsSync, lstatSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createSocketServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { terminateOwnedTree } from "./verify-production.mjs";
import { ROOT } from "./production-inventory.mjs";

export function prepareVerificationTypes(root, dist) {
  if (typeof dist !== "string" || !/^\.next\/verify-[a-z0-9-]{1,80}$/.test(dist)) {
    throw new Error("Set PHOENIX_FRONTEND_VERIFY_DIST to a dedicated .next/verify-<id>");
  }
  const frontend = join(root, "apps/frontend");
  const directory = join(frontend, ".next/verification-config");
  for (const path of [join(frontend, ".next"), directory]) {
    if (existsSync(path) && lstatSync(path).isSymbolicLink()) throw new Error("Verification configuration must not use symbolic links");
  }
  const base = JSON.parse(readFileSync(join(frontend, "tsconfig.json"), "utf8"));
  const identifier = dist.slice(".next/".length);
  const configuration = {
    extends: "../../tsconfig.json",
    // Next's webpack resolver does not reliably inherit `paths` from an extended
    // configuration, so the managed file states the app root and the `@/*` map
    // explicitly. Both are relative to this file (`apps/frontend/.next/...`).
    compilerOptions: {
      baseUrl: "../..",
      paths: base.compilerOptions?.paths ?? { "@/*": ["./src/*"] },
      incremental: false,
      plugins: [{ name: "next" }],
    },
    include: (base.include ?? ["**/*.ts", "**/*.tsx", "next-env.d.ts"])
      .filter((path) => !path.startsWith(".next/")).map((path) => `../../${path}`)
      // Next checks this literal app-relative entry; the preceding relative entry
      // is the one TypeScript resolves from this managed config's directory.
      .concat([`../${identifier}/types/**/*.ts`, `${dist}/types/**/*.ts`]),
    exclude: (base.exclude ?? ["node_modules"]).map((path) => `../../${path}`).concat(["node_modules"]),
  };
  mkdirSync(directory, { recursive: true });
  const path = join(directory, `${identifier}.json`);
  const text = JSON.stringify(configuration, null, 2) + "\n";
  if (existsSync(path)) {
    if (lstatSync(path).isSymbolicLink() || statSync(path).size > 64 * 1024 || readFileSync(path, "utf8") !== text) {
      throw new Error("Verification TypeScript configuration differs; choose a fresh verification id instead of overwriting it");
    }
  } else writeFileSync(path, text, { flag: "wx" });
  return path;
}

export function verificationFrontendArtifact(root, dist) {
  if (typeof dist !== "string" || !/^\.next\/verify-[a-z0-9-]{1,80}$/.test(dist)) {
    throw new Error("Set PHOENIX_FRONTEND_VERIFY_DIST to the dedicated .next/verify-<id> used for the frontend build");
  }
  const frontend = join(root, "apps/frontend");
  const directory = join(frontend, dist);
  const buildIdPath = join(directory, "BUILD_ID");
  if (!existsSync(buildIdPath)) throw new Error("Build the dedicated verification frontend before launching the fixture");
  for (const path of [join(frontend, ".next"), directory, buildIdPath]) {
    if (lstatSync(path).isSymbolicLink()) throw new Error("Verification artifacts must not be symbolic links");
  }
  if (!statSync(buildIdPath).isFile() || statSync(buildIdPath).size > 4096) throw new Error("Invalid frontend verification BUILD_ID");
  const buildId = readFileSync(buildIdPath, "utf8").trim();
  if (!buildId || /[\r\n]/.test(buildId)) throw new Error("Invalid frontend verification BUILD_ID");
  return { directory, dist, buildId };
}

export function fixtureEnvironment(inherited, { home, temporary, plugins, configPath, token, frontendUrl, dist }) {
  const environment = { ...inherited };
  // Configuration aliases and credential-shaped variables must not steer this fixture.
  for (const name of Object.keys(environment)) {
    const key = name.toUpperCase();
    if (key.startsWith("PHOENIX_") || key.startsWith("NEXT_PUBLIC_")
        || ["NODE_OPTIONS", "NEXT_CONFIG_BUILD_OUTPUT", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"].includes(key)
        || /(?:API_?KEY|TOKEN|PASSWORD|SECRET|CREDENTIAL)/i.test(name)) delete environment[name];
  }
  return { ...environment, HOME: home, USERPROFILE: home, APPDATA: home, LOCALAPPDATA: home,
    TEMP: temporary, TMP: temporary, PHOENIX_HOME: home, PHOENIX_PLUGIN_DIR: plugins, XDG_CONFIG_HOME: home,
    XDG_DATA_HOME: home, PHOENIX_CONFIG: configPath, PHOENIX_FIXTURE_TOKEN: token,
    PHOENIX_FIXTURE_MODEL_KEY: "fixture-only-no-external-provider", PHOENIX_FRONTEND_URL: frontendUrl,
    PHOENIX_FRONTEND_VERIFY_DIST: dist, NEXT_PUBLIC_GATEWAY_URL: "/api", RUST_BACKTRACE: "0", NO_COLOR: "1",
    NO_PROXY: "127.0.0.1,localhost,::1" };
}

/** Deterministic fixture configuration. Exported so the wire address is testable. */
export function fixtureConfig({ apiPort, modelPort, frontendUrl, datastore }) {
  return `default_model = "fixture-model"
[server]
bind = "127.0.0.1"
port = ${apiPort}
api_token = "env:PHOENIX_FIXTURE_TOKEN"
cors_origins = ["${frontendUrl}"]
[database]
engine = "surreal"
[database.surreal]
path = '${datastore.replaceAll("\\", "/")}'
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
base_url = "http://127.0.0.1:${modelPort}"
api_key = "env:PHOENIX_FIXTURE_MODEL_KEY"
[[models]]
id = "fixture-model"
provider = "fixture"
model = "fixture-model"
context_window = 32768
max_output_tokens = 128
`;
}

export async function startIsolatedRuntime() {
const frontendArtifact = verificationFrontendArtifact(ROOT, process.env.PHOENIX_FRONTEND_VERIFY_DIST);
const binary = join(ROOT, "target/debug", process.platform === "win32" ? "phoenix-verification.exe" : "phoenix-verification");
if (!existsSync(binary)) throw new Error("Build the opt-in fixture binary: cargo build -p phoenix-cli --bin phoenix-verification --features verification-runtime --locked -j 1");
const temporaryRoot = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp", "opencode") : join(tmpdir(), "opencode");
mkdirSync(temporaryRoot, { recursive: true });
const directory = join(temporaryRoot, `phoenix-runtime-fixture-${randomUUID()}`);
mkdirSync(directory);
const home = join(directory, "home");
mkdirSync(home);
const plugins = join(home, "plugins");
const temporary = join(directory, "tmp");
mkdirSync(plugins);
mkdirSync(temporary);

async function freePort() {
  const server = createSocketServer();
  await new Promise((done, reject) => { server.once("error", reject); server.listen(0, "127.0.0.1", done); });
  const port = server.address().port;
  await new Promise((done) => server.close(done));
  return port;
}

const apiPort = await freePort();
const frontendPort = await freePort();
const token = randomBytes(32).toString("hex");
const controlToken = randomBytes(32).toString("hex");
const children = new Set();
let backend;
let generation = 0;
let closing = false;
let modelCalls = 0;
let restarting = false;
let receipt;

const model = createServer(async (request, response) => {
  if (request.url === "/__fixture/status" && request.headers.authorization === `Bearer ${controlToken}`) {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ model_calls: modelCalls, backend_generation: generation, fixture: true }));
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
  const id = `fixture-${randomUUID()}`;
  const usage = { prompt_tokens: 20, completion_tokens: 8, total_tokens: 28 };
  if (body.stream) {
    response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    response.write(`data: ${JSON.stringify({ id, object: "chat.completion.chunk", model: "fixture-model", choices: [{ index: 0, delta: { role: "assistant", content: "PHOENIX_ISOLATED_OK" }, finish_reason: null }] })}\n\n`);
    response.write(`data: ${JSON.stringify({ id, object: "chat.completion.chunk", model: "fixture-model", choices: [{ index: 0, delta: {}, finish_reason: "stop" }], usage })}\n\n`);
    response.end("data: [DONE]\n\n");
  } else {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify({ id, object: "chat.completion", model: "fixture-model", choices: [{ index: 0, message: { role: "assistant", content: "PHOENIX_ISOLATED_OK" }, finish_reason: "stop" }], usage }));
  }
});
await new Promise((done, reject) => { model.once("error", reject); model.listen(0, "127.0.0.1", done); });
const modelPort = model.address().port;
const apiUrl = `http://127.0.0.1:${apiPort}`;
const frontendUrl = `http://127.0.0.1:${frontendPort}`;
const configPath = join(directory, "phoenix.toml");
writeFileSync(configPath, fixtureConfig({
  apiPort, modelPort, frontendUrl, datastore: join(directory, "datastore"),
}), { flag: "wx" });

const environment = fixtureEnvironment(process.env, { home, temporary, plugins, configPath, token,
  frontendUrl, dist: frontendArtifact.dist });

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
  await startBackend();
  const frontend = start(process.execPath, [join(ROOT, "apps/frontend/node_modules/next/dist/bin/next"), "start", "-H", "127.0.0.1", "-p", String(frontendPort)],
    join(ROOT, "apps/frontend"), { ...environment, PHOENIX_API_URL: apiUrl, PHOENIX_API_TOKEN: token }, "frontend");
  await ready(`${frontendUrl}/api/ready`, frontend);
  receipt = { schema_version: 1, directory, api_url: apiUrl, frontend_url: frontendUrl,
    control_url: `http://127.0.0.1:${modelPort}/__fixture`, control_token: controlToken, api_token: token,
    datastore: join(directory, "datastore"), binary, controller_pid: process.pid, frontend_pid: frontend.pid,
    frontend_artifact: frontendArtifact, started_at: new Date().toISOString(),
    model: "deterministic fixture, not a real provider", operator_datastore_used: false };
  saveReceipt("ready", true);
  console.log(JSON.stringify({ status: "ready", fixture: join(directory, "fixture.json"), frontend_url: frontendUrl,
    api_url: apiUrl, frontend_dist: frontendArtifact.dist, model: "deterministic isolated fixture", operator_datastore_used: false }));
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
    console.log(JSON.stringify({ typescript_configuration: prepareVerificationTypes(ROOT, process.env.PHOENIX_FRONTEND_VERIFY_DIST) }));
  } else if (process.argv.length === 2) {
    await startIsolatedRuntime();
  } else throw new Error("Use --prepare-frontend or launch the isolated runtime without additional arguments");
}
