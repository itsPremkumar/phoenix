#!/usr/bin/env node
/**
 * SurrealDB migration integrity gate.
 *
 * Modes:
 *   --lint   (default) Scan migration .surql files for unreviewed destructive
 *            statements. No DB required.
 *   --smoke  Apply/check migrations against a real external SurrealDB endpoint
 *            using an isolated random namespace/database, then clean up.
 *
 * Smoke applies migrations by reading .surql files in order (default) or by
 * running --command with isolated endpoint/ns/db exported as env vars.
 *
 * No embedded SurrealDB. No cargo.
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

function readDefaultSurrealEndpoint() {
  const endpointsPath = new URL("../../config/endpoints.json", import.meta.url);
  const endpoints = JSON.parse(fs.readFileSync(endpointsPath, "utf8"));
  return `ws://${endpoints.host}:${endpoints.surreal}`;
}

const DEFAULT_ENDPOINT = process.env.PHOENIX_SURREAL_ENDPOINT || readDefaultSurrealEndpoint();
export const DEFAULT_NS = process.env.PHOENIX_SURREAL_NAMESPACE || "phoenix_test";
const DEFAULT_MIGRATIONS_DIR = "crates/platform/storage/phoenix-storage-schema/migrations";

function readSurrealCredential(env, key) {
  // Accept both PHOENIX_SURREAL_* and legacy-style *_USERNAME/*_PASSWORD names.
  const direct = env[`PHOENIX_SURREAL_${key}`];
  if (direct) return direct;
  const legacy = key === "USER" ? env.PHOENIX_SURREAL_USERNAME : env.PHOENIX_SURREAL_PASSWORD;
  return legacy ?? "";
}

const DESTRUCTIVE_RULES = [
  { rule: "DROP_TABLE", re: /^\s*DROP\s+TABLE\b/i },
  { rule: "DROP_FIELD", re: /^\s*DROP\s+FIELD\b/i },
  { rule: "DROP_INDEX", re: /^\s*DROP\s+INDEX\b/i },
  { rule: "DROP_EVENT", re: /^\s*DROP\s+EVENT\b/i },
  { rule: "DROP_FUNCTION", re: /^\s*DROP\s+FUNCTION\b/i },
  { rule: "DROP_ANALYZER", re: /^\s*DROP\s+ANALYZER\b/i },
  { rule: "REMOVE_NAMESPACE", re: /^\s*REMOVE\s+NAMESPACE\b/i },
  { rule: "REMOVE_DATABASE", re: /^\s*REMOVE\s+DATABASE\b/i },
  { rule: "REMOVE_TABLE", re: /^\s*REMOVE\s+TABLE\b/i },
  { rule: "REMOVE_FIELD", re: /^\s*REMOVE\s+FIELD\b/i },
  { rule: "REMOVE_INDEX", re: /^\s*REMOVE\s+INDEX\b/i },
  { rule: "REMOVE_EVENT", re: /^\s*REMOVE\s+EVENT\b/i },
  { rule: "REMOVE_FUNCTION", re: /^\s*REMOVE\s+FUNCTION\b/i },
  { rule: "REMOVE_ANALYZER", re: /^\s*REMOVE\s+ANALYZER\b/i },
  { rule: "REMOVE_USER", re: /^\s*REMOVE\s+USER\b/i },
  { rule: "REMOVE_PARAM", re: /^\s*REMOVE\s+PARAM\b/i },
  { rule: "DELETE", re: /^\s*DELETE\b/i },
  { rule: "TRUNCATE", re: /^\s*TRUNCATE\b/i },
];

export function randomIdent(prefix = "mig_smoke") {
  const stamp = Date.now().toString(36);
  const rand = Math.random().toString(36).slice(2, 10);
  return `${prefix}_${stamp}_${rand}`.replace(/[^a-zA-Z0-9_]/g, "_").toLowerCase();
}

export function parseArgs(argv) {
  const args = {
    mode: "lint",
    endpoint: DEFAULT_ENDPOINT,
    username: readSurrealCredential(process.env, "USER"),
    password: readSurrealCredential(process.env, "PASS"),
    namespace: DEFAULT_NS,
    database: randomIdent("mig_smoke"),
    migrationsDir: DEFAULT_MIGRATIONS_DIR,
    allowlist: null,
    onlyFiles: null,
    command: null,
    timeoutMs: 30000,
    dryRun: false,
    noCleanup: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    const next = () => {
      if (i + 1 >= argv.length) throw new Error(`${arg} requires a value`);
      i += 1;
      return argv[i];
    };
    if (arg === "--smoke") args.mode = "smoke";
    else if (arg === "--lint") args.mode = "lint";
    else if (arg === "--endpoint") args.endpoint = next();
    else if (arg.startsWith("--endpoint=")) args.endpoint = arg.slice("--endpoint=".length);
    else if (arg === "--username" || arg === "--user") args.username = next();
    else if (arg.startsWith("--username=")) args.username = arg.slice("--username=".length);
    else if (arg.startsWith("--user=")) args.username = arg.slice("--user=".length);
    else if (arg === "--password" || arg === "--pass") args.password = next();
    else if (arg.startsWith("--password=")) args.password = arg.slice("--password=".length);
    else if (arg.startsWith("--pass=")) args.password = arg.slice("--pass=".length);
    else if (arg === "--namespace" || arg === "--ns") args.namespace = next();
    else if (arg.startsWith("--namespace=")) args.namespace = arg.slice("--namespace=".length);
    else if (arg.startsWith("--ns=")) args.namespace = arg.slice("--ns=".length);
    else if (arg === "--database" || arg === "--db") args.database = next();
    else if (arg.startsWith("--database=")) args.database = arg.slice("--database=".length);
    else if (arg.startsWith("--db=")) args.database = arg.slice("--db=".length);
    else if (arg === "--migrations-dir") args.migrationsDir = next();
    else if (arg.startsWith("--migrations-dir=")) args.migrationsDir = arg.slice("--migrations-dir=".length);
    else if (arg === "--allowlist") args.allowlist = next();
    else if (arg.startsWith("--allowlist=")) args.allowlist = arg.slice("--allowlist=".length);
    else if (arg === "--only-files") args.onlyFiles = next().split(",").map((s) => s.trim()).filter(Boolean);
    else if (arg.startsWith("--only-files=")) args.onlyFiles = arg.slice("--only-files=".length).split(",").map((s) => s.trim()).filter(Boolean);
    else if (arg === "--command") args.command = next();
    else if (arg.startsWith("--command=")) args.command = arg.slice("--command=".length);
    else if (arg === "--timeout-ms") args.timeoutMs = Number(next());
    else if (arg.startsWith("--timeout-ms=")) args.timeoutMs = Number(arg.slice("--timeout-ms=".length));
    else if (arg === "--dry-run") args.dryRun = true;
    else if (arg === "--no-cleanup") args.noCleanup = true;
    else if (arg === "--help" || arg === "-h") args.help = true;
    else throw new Error(`Unknown argument: ${arg}`);
  }

  if (!Number.isFinite(args.timeoutMs) || args.timeoutMs <= 0) {
    throw new Error("--timeout-ms must be a positive number");
  }
  if (!args.endpoint || typeof args.endpoint !== "string") {
    throw new Error("--endpoint must be a non-empty string");
  }
  if (!args.namespace || !args.database) {
    throw new Error("namespace and database must be non-empty");
  }
  return args;
}

export function toHttpEndpoint(endpoint) {
  if (endpoint.startsWith("wss://")) return `https://${endpoint.slice("wss://".length)}`;
  if (endpoint.startsWith("ws://")) return `http://${endpoint.slice("ws://".length)}`;
  return endpoint;
}

export function buildSurrealSqlHeaders({ ns, db, username, password }) {
  const headers = {
    Accept: "application/json",
    "Content-Type": "text/plain",
    NS: ns,
    DB: db,
  };
  if (username && password) {
    const token = Buffer.from(`${username}:${password}`, "utf8").toString("base64");
    headers.Authorization = `Basic ${token}`;
  }
  return headers;
}

function stripSqlComments(text) {
  // Remove /* */ block comments and -- line comments while preserving newlines for line counting.
  let out = "";
  let i = 0;
  let lineComment = false;
  let blockComment = false;
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (lineComment) {
      if (ch === "\n") { lineComment = false; out += ch; }
      else out += " ";
      i += 1;
      continue;
    }
    if (blockComment) {
      if (ch === "*" && next === "/") { blockComment = false; out += "  "; i += 2; continue; }
      out += ch === "\n" ? "\n" : " ";
      i += 1;
      continue;
    }
    if (ch === "-" && next === "-") { lineComment = true; out += "  "; i += 2; continue; }
    if (ch === "/" && next === "*") { blockComment = true; out += "  "; i += 2; continue; }
    out += ch;
    i += 1;
  }
  return out;
}

export function isDestructiveStatement(sql) {
  const trimmed = sql.trim();
  if (!trimmed) return null;
  for (const { rule, re } of DESTRUCTIVE_RULES) {
    if (re.test(trimmed)) return rule;
  }
  return null;
}

export function scanSqlText(text, file) {
  const stripped = stripSqlComments(text);
  const lines = stripped.split(/\r?\n/);
  const findings = [];
  for (let idx = 0; idx < lines.length; idx += 1) {
    const line = lines[idx];
    const rule = isDestructiveStatement(line);
    if (rule) {
      findings.push({
        file,
        line: idx + 1,
        rule,
        text: line.trim(),
      });
    }
  }
  return findings;
}

export function loadAllowlist(filePath) {
  if (!filePath) return { allow: [] };
  const raw = JSON.parse(fs.readFileSync(filePath, "utf8"));
  if (!raw || typeof raw !== "object" || !Array.isArray(raw.allow)) {
    throw new Error(`allowlist must be a JSON object with an "allow" array: ${filePath}`);
  }
  for (const entry of raw.allow) {
    if (!entry || typeof entry !== "object" || typeof entry.file !== "string" || typeof entry.rule !== "string") {
      throw new Error(`invalid allowlist entry in ${filePath}`);
    }
  }
  return raw;
}

export function isAllowlisted(finding, allowlist) {
  if (!allowlist || !Array.isArray(allowlist.allow)) return false;
  return allowlist.allow.some((entry) => {
    if (entry.file !== finding.file) return false;
    if (entry.rule !== finding.rule) return false;
    if (entry.line !== undefined && entry.line !== finding.line) return false;
    return true;
  });
}

export function scanMigrationDir(dir, options = {}) {
  const allowlist = options.allowlist ?? { allow: [] };
  const onlyFiles = options.onlyFiles ? new Set(options.onlyFiles) : null;
  if (!fs.existsSync(dir)) {
    throw new Error(`migrations dir not found: ${dir}`);
  }
  const names = fs.readdirSync(dir)
    .filter((name) => name.endsWith(".surql"))
    .filter((name) => (onlyFiles ? onlyFiles.has(name) : true))
    .sort();

  const findings = [];
  for (const name of names) {
    const full = path.join(dir, name);
    const text = fs.readFileSync(full, "utf8");
    for (const finding of scanSqlText(text, name)) {
      if (!isAllowlisted(finding, allowlist)) findings.push(finding);
    }
  }
  return { scannedFiles: names.length, findings, files: names };
}

function formatFindings(findings) {
  return findings.map((f) => `${f.file}:${f.line} [${f.rule}] ${f.text}`).join("\n");
}

async function surrealSql({ endpoint, ns, db, username, password, sql, timeoutMs }) {
  const url = `${toHttpEndpoint(endpoint).replace(/\/$/, "")}/sql`;
  const headers = buildSurrealSqlHeaders({ ns, db, username, password });
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const res = await fetch(url, {
      method: "POST",
      headers,
      body: sql,
      signal: controller.signal,
    });
    const text = await res.text();
    let json = null;
    try { json = JSON.parse(text); } catch { /* keep text */ }
    if (!res.ok) {
      throw new Error(`SurrealDB HTTP ${res.status} ${res.statusText}: ${text.slice(0, 500)}`);
    }
    // SurrealDB returns an array of statement results; individual entries may have status ERR.
    if (Array.isArray(json)) {
      const errors = json.filter((entry) => entry && entry.status === "ERR");
      if (errors.length > 0) {
        const msg = errors.map((e) => e.result || e.detail || JSON.stringify(e)).join("; ");
        throw new Error(`SurrealDB SQL error: ${msg}`);
      }
    }
    return { status: res.status, json, text };
  } finally {
    clearTimeout(timer);
  }
}

async function applyMigrationsFromDir({ endpoint, ns, db, username, password, migrationsDir, timeoutMs, dryRun }) {
  if (!fs.existsSync(migrationsDir)) {
    throw new Error(`migrations dir not found: ${migrationsDir}`);
  }
  const files = fs.readdirSync(migrationsDir).filter((n) => n.endsWith(".surql")).sort();
  if (files.length === 0) {
    throw new Error(`no .surql migration files found in ${migrationsDir}`);
  }
  for (const name of files) {
    const full = path.join(migrationsDir, name);
    const sql = fs.readFileSync(full, "utf8");
    if (dryRun) {
      console.log(`[dry-run] would apply ${name} (${sql.length} bytes)`);
      continue;
    }
    await surrealSql({ endpoint, ns, db, username, password, sql, timeoutMs });
    console.log(`applied ${name}`);
  }
  return { applied: files.length, files };
}

async function runCommandSmoke({ command, endpoint, ns, db, username, password }) {
  if (!command) throw new Error("--command is required for command smoke mode");
  console.log(`running migration command: ${command}`);
  execFileSync(command, {
    stdio: "inherit",
    shell: true,
    env: {
      ...process.env,
      PHOENIX_SURREAL_ENDPOINT: endpoint,
      PHOENIX_SURREAL_USERNAME: username,
      PHOENIX_SURREAL_PASSWORD: password,
      PHOENIX_SURREAL_NAMESPACE: ns,
      PHOENIX_SURREAL_DATABASE: db,
      PHOENIX_TEST_SURREAL_ENDPOINT: toHttpEndpoint(endpoint),
    },
  });
}

async function smoke(args) {
  const { endpoint, username, password, namespace, database, migrationsDir, command, timeoutMs, dryRun, noCleanup } = args;
  if (!username || !password) {
    throw new Error(
      "Smoke mode requires explicit credentials. Pass --username/--password or set PHOENIX_SURREAL_USER/PHOENIX_SURREAL_PASS (or PHOENIX_SURREAL_USERNAME/PASSWORD).",
    );
  }
  const httpEndpoint = toHttpEndpoint(endpoint);
  console.log(`DB migration smoke`);
  console.log(`  endpoint:  ${endpoint} (${httpEndpoint})`);
  console.log(`  namespace: ${namespace}`);
  console.log(`  database:  ${database}`);
  console.log(`  mode:      ${command ? "command" : "apply-sql-files"}`);

  // Connectivity check / create isolated namespace+db by running a trivial query.
  if (!dryRun) {
    await surrealSql({ endpoint, ns: namespace, db: database, username, password, sql: "DEFINE NAMESPACE IF NOT EXISTS `" + namespace.replace(/`/g, "``") + "`; DEFINE DATABASE IF NOT EXISTS `" + database.replace(/`/g, "``") + "`; SELECT 1 AS ok;", timeoutMs });
    console.log("  connectivity: ok");
  } else {
    console.log("[dry-run] would connect and create isolated namespace/database");
  }

  let cleaned = false;
  try {
    if (command) {
      if (dryRun) console.log(`[dry-run] would run command: ${command}`);
      else await runCommandSmoke({ command, endpoint, ns: namespace, db: database, username, password });
    } else {
      const result = await applyMigrationsFromDir({ endpoint, ns: namespace, db: database, username, password, migrationsDir, timeoutMs, dryRun });
      console.log(`  migrations applied: ${result.applied}`);
    }

    // Sanity check: DB responds after migrations.
    if (!dryRun) {
      await surrealSql({ endpoint, ns: namespace, db: database, username, password, sql: "INFO FOR DB;", timeoutMs });
      console.log("  post-migration INFO FOR DB: ok");
    }
  } finally {
    if (!noCleanup && !dryRun) {
      try {
        // Clean up the isolated database. Use root-level namespace context.
        await surrealSql({
          endpoint,
          ns: namespace,
          db: database,
          username,
          password,
          sql: `REMOVE DATABASE IF EXISTS \`${database.replace(/`/g, "``")}\`;`,
          timeoutMs,
        });
        cleaned = true;
        console.log(`  cleanup: removed database ${database}`);
      } catch (err) {
        console.error(`  cleanup warning (non-fatal): ${err instanceof Error ? err.message : String(err)}`);
      }
    } else if (noCleanup) {
      console.log("  cleanup: skipped (--no-cleanup)");
    }
  }

  return { ok: true, cleaned };
}

function lint(args) {
  const allowlist = loadAllowlist(args.allowlist);
  const result = scanMigrationDir(args.migrationsDir, { allowlist, onlyFiles: args.onlyFiles });
  console.log(`DB migration lint: scanned ${result.scannedFiles} file(s) in ${args.migrationsDir}`);
  if (result.findings.length > 0) {
    console.error(`Found ${result.findings.length} unreviewed destructive statement(s):`);
    console.error(formatFindings(result.findings));
    console.error("Add an allowlist entry (file + rule + reason) for reviewed cases, or remove the destructive statement.");
    return { ok: false, findings: result.findings, scannedFiles: result.scannedFiles };
  }
  console.log("No unreviewed destructive migration statements found.");
  return { ok: true, findings: [], scannedFiles: result.scannedFiles };
}

function printHelp() {
  console.log(`Usage: node scripts/qa/db-migration-smoke.mjs [--lint|--smoke] [options]

Modes:
  --lint                 Scan .surql migrations for unreviewed destructive statements (default)
  --smoke                Apply/check migrations against a real external SurrealDB endpoint

Options:
  --endpoint <url>       SurrealDB endpoint (default: env PHOENIX_SURREAL_ENDPOINT or config/endpoints.json)
  --username <name>      DB username (required for --smoke; default: env PHOENIX_SURREAL_USER/USERNAME)
  --password <pass>      DB password (required for --smoke; default: env PHOENIX_SURREAL_PASS/PASSWORD)
  --namespace <ns>       Namespace (default: env PHOENIX_SURREAL_NAMESPACE or ${DEFAULT_NS})
  --database <db>        Database (default: random isolated name)
  --migrations-dir <dir> Migration .surql directory
  --allowlist <path>     JSON allowlist for destructive-lint findings
  --only-files <a,b>     Limit lint to specific migration filenames (for new-files checks)
  --command <cmd>        Smoke mode: run this command instead of applying .surql files
  --timeout-ms <n>       HTTP timeout per request (default: 30000)
  --dry-run              Print actions without connecting/executing
  --no-cleanup           Keep isolated smoke database (debug only)
  -h, --help             Show help`);
}

async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    printHelp();
    return;
  }
  if (args.mode === "smoke") {
    const result = await smoke(args);
    if (!result.ok) process.exit(1);
    return;
  }
  const result = lint(args);
  if (!result.ok) process.exit(1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    console.error(`db-migration-smoke: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  });
}
