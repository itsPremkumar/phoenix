#!/usr/bin/env node
/**
 * Validate SurrealQL embedded in Rust sources.
 *
 * Extracts plain string literals passed as the first argument of the
 * SurrealDB client calls `query`, `query_with`, `execute` and `execute_with`
 * from crates/ ** / *.rs, and runs `surreal validate --json` on each unique
 * statement with the pinned SurrealDB CLI (config/versions.json). A statement
 * that does not parse is a failure unless its exact text is listed in the
 * reviewed allowlist powershell/qa/rust-surrealql-allowlist.json.
 *
 * Only plain string literals are extracted. Arguments that are variables,
 * format!/concat! results or any other expression are dynamic fragments with
 * interpolation and are reported as skipped, never silently validated. A tree
 * that yields zero literal statements is a failure: a filter that matches
 * nothing must never read as a pass.
 *
 * Usage:
 *   node scripts/qa/validate-rust-surrealql.mjs
 *   node scripts/qa/validate-rust-surrealql.mjs --root <dir> --allowlist <file>
 *   node scripts/qa/validate-rust-surrealql.mjs --json
 *
 * Exit codes: 0 = every statement valid or known-allowlisted;
 *             1 = an invalid statement is not allowlisted, the CLI produced no
 *                 usable result, or no statement was extracted;
 *             2 = usage error or the pinned SurrealDB CLI cannot be resolved.
 */
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { maskRust } from "../inventory/surrealdb-audit.mjs";

const SCRIPT_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const METHODS = /\.\s*(query_with|query|execute_with|execute)\s*(?:::\s*<[^;{}]*?>\s*)?\(/g;
const STATEMENTS_PER_BATCH = 200;

function parseArgs(argv) {
  const options = { root: SCRIPT_ROOT, allowlist: null, json: false, surreal: null };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--json") options.json = true;
    else if (arg === "--root") options.root = resolve(argv[++index] ?? "");
    else if (arg === "--allowlist") options.allowlist = resolve(argv[++index] ?? "");
    else if (arg === "--surreal") options.surreal = argv[++index] ?? "";
    else throw new Error(`Unknown option ${arg}`);
  }
  options.root = resolve(options.root);
  if (!options.allowlist) options.allowlist = join(options.root, "powershell/qa/rust-surrealql-allowlist.json");
  return options;
}

function rustFiles(directory) {
  if (!existsSync(directory)) return [];
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return rustFiles(path);
    return entry.isFile() && entry.name.endsWith(".rs") ? [path] : [];
  }).sort();
}

// End of the first argument of the call whose `(` is at `open`: the first
// top-level comma or the matching `)`. String contents are masked, so commas
// and parentheses inside literals cannot confuse the scan.
function firstArgumentEnd(mask, open) {
  let depth = 0;
  for (let position = open + 1; position < mask.length; position += 1) {
    const character = mask[position];
    if ("([{".includes(character)) depth += 1;
    else if (")]}".includes(character)) {
      if (depth === 0) return position;
      depth -= 1;
    } else if (character === "," && depth === 0) return position;
  }
  throw new Error(`Unterminated call at ${open}`);
}

function decodeEscape(text, index) {
  const next = text[index];
  switch (next) {
    case "n": return ["\n", index + 1];
    case "r": return ["\r", index + 1];
    case "t": return ["\t", index + 1];
    case "0": return ["\0", index + 1];
    case "\\": return ["\\", index + 1];
    case "'": return ["'", index + 1];
    case '"': return ['"', index + 1];
    case "x": return [String.fromCharCode(Number.parseInt(text.slice(index + 1, index + 3), 16)), index + 3];
    case "u": {
      const match = /^u\{([0-9a-fA-F]+)\}/.exec(text.slice(index));
      if (!match) return ["u", index + 1];
      return [String.fromCodePoint(Number.parseInt(match[1], 16)), index + match[0].length];
    }
    case "\n": {
      // Rust line continuation: backslash, newline, then leading whitespace.
      let position = index + 1;
      while (position < text.length && /\s/.test(text[position])) position += 1;
      return ["", position];
    }
    default: return [next ?? "", index + 1];
  }
}

// Parses a string literal starting at `start`. Returns the decoded value and
// the index after the literal, or null when the text there is not a plain
// string literal (raw strings are supported; byte and C strings are not).
function parseStringLiteral(text, start) {
  let index = start;
  while (index < text.length && /\s/.test(text[index])) index += 1;
  if (text[index] === "&") {
    index += 1;
    while (index < text.length && /\s/.test(text[index])) index += 1;
  }
  if (text[index] === "b" || text[index] === "c") return null;
  const raw = /^r(#*)"/.exec(text.slice(index));
  if (raw) {
    const hashes = raw[1];
    const close = `"${hashes}`;
    const bodyStart = index + raw[0].length;
    const end = text.indexOf(close, bodyStart);
    if (end < 0) return null;
    return { value: text.slice(bodyStart, end), end: end + close.length };
  }
  if (text[index] !== '"') return null;
  let value = "";
  index += 1;
  while (index < text.length) {
    const character = text[index];
    if (character === '"') return { value, end: index + 1 };
    if (character === "\\") {
      const [decoded, next] = decodeEscape(text, index + 1);
      value += decoded;
      index = next;
      continue;
    }
    value += character;
    index += 1;
  }
  return null;
}

// Every plain-literal first argument of a Surreal call in one Rust file.
export function extractFromRust(relativePath, text) {
  const mask = maskRust(text);
  const extracted = [];
  const skipped = [];
  for (const match of mask.matchAll(METHODS)) {
    const method = match[1];
    const open = match.index + match[0].length - 1;
    const end = firstArgumentEnd(mask, open);
    const argument = text.slice(open + 1, end).trim();
    const literal = parseStringLiteral(text, open + 1);
    const remainder = literal ? text.slice(literal.end, end).trim() : null;
    const line = text.slice(0, match.index).split("\n").length;
    if (!literal || remainder !== "" || literal.value.trim() === "") {
      skipped.push({ file: relativePath, line, method, argument: argument.split("\n")[0].slice(0, 120) });
      continue;
    }
    extracted.push({ file: relativePath, line, method, statement: literal.value });
  }
  return { extracted, skipped };
}

export function statementHash(statement) {
  return createHash("sha256").update(statement, "utf8").digest("hex");
}

function versionTokens(text) {
  return [...String(text).matchAll(/(?<![\d.])\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?![\d.])/g)].map((match) => match[0]);
}

function readPinnedVersion(root) {
  const candidate = join(root, "config/versions.json");
  if (!existsSync(candidate)) return null;
  try {
    const document = JSON.parse(readFileSync(candidate, "utf8"));
    return typeof document.surrealdb === "string" && document.surrealdb.trim() ? document.surrealdb.trim() : null;
  } catch {
    return null;
  }
}

function componentCandidates(version) {
  const root = join(homedir(), ".surrealdb", "components", "db", version);
  const names = process.platform === "win32" ? ["surreal-db.exe", "surreal.exe"] : ["surreal-db", "surreal"];
  return names.map((name) => join(root, name)).filter((path) => existsSync(path));
}

// Resolves the pinned database CLI and its command prefix. `surreal --version`
// may report a launcher version, so `db --version` is probed first exactly like
// powershell/shared/Phoenix.Surreal.ps1 does.
export function resolveSurrealCli({ explicit, version }) {
  const candidates = explicit ? [explicit] : componentCandidates(version);
  if (!candidates.length) {
    throw new Error(`SurrealDB ${version} is not installed under ${join(homedir(), ".surrealdb", "components", "db", version)}; install it with powershell/entrypoints/install-surrealdb.ps1`);
  }
  const executable = candidates[0];
  for (const prefix of [["db"], []]) {
    const probe = spawnSync(executable, [...prefix, "--version"], { encoding: "utf8" });
    const output = `${probe.stdout ?? ""}${probe.stderr ?? ""}`.trim();
    if (probe.status === 0 && versionTokens(output).includes(version)) {
      return { executable, prefix, version: output };
    }
  }
  const probe = spawnSync(executable, ["--version"], { encoding: "utf8" });
  throw new Error(`SurrealDB CLI at ${executable} does not report the pinned ${version}: ${`${probe.stdout ?? ""}${probe.stderr ?? ""}`.trim()}`);
}

function validateStatements(statements, cli, workRoot) {
  const results = new Map();
  for (let offset = 0; offset < statements.length; offset += STATEMENTS_PER_BATCH) {
    const batch = statements.slice(offset, offset + STATEMENTS_PER_BATCH);
    const directory = join(workRoot, `batch-${offset / STATEMENTS_PER_BATCH}`);
    mkdirSync(directory, { recursive: true });
    const byFile = new Map();
    batch.forEach((entry, index) => {
      const name = `stmt-${String(offset + index).padStart(6, "0")}.surql`;
      writeFileSync(join(directory, name), entry.statement, "utf8");
      byFile.set(name, entry);
    });
    const pattern = `${directory.replaceAll("\\", "/")}/*.surql`;
    const run = spawnSync(cli.executable, [...cli.prefix, "validate", "--json", pattern], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    // The CLI writes the JSON report to stdout on success and to stderr when a
    // file is invalid (exit 1); logs may share the stream, so parse the first
    // embedded document that carries a `files` array.
    let document = null;
    for (const raw of [run.stdout ?? "", run.stderr ?? ""]) {
      const start = raw.indexOf("{");
      const end = raw.lastIndexOf("}");
      if (start < 0 || end <= start) continue;
      try {
        const candidate = JSON.parse(raw.slice(start, end + 1));
        if (Array.isArray(candidate.files)) {
          document = candidate;
          break;
        }
      } catch {
        // Try the other stream.
      }
    }
    if (!document) {
      throw new Error(`surreal validate produced no parseable result (exit ${run.status}): ${(run.stdout ?? "").trim() || (run.stderr ?? "").trim()}`);
    }
    const seen = new Set();
    for (const file of document.files) {
      const name = String(file.path ?? "").split(/[\\/]/).pop();
      const entry = byFile.get(name);
      if (!entry || seen.has(name)) continue;
      seen.add(name);
      results.set(entry, file.valid === true ? { valid: true } : { valid: false, error: String(file.error ?? "invalid without an error message") });
    }
    for (const [name, entry] of byFile) {
      if (!seen.has(name)) results.set(entry, { valid: false, error: "validator returned no result for this statement" });
    }
  }
  return results;
}

function readAllowlist(path) {
  if (!existsSync(path)) return { entries: [], problem: null };
  try {
    const document = JSON.parse(readFileSync(path, "utf8"));
    const entries = Array.isArray(document) ? document : Array.isArray(document.entries) ? document.entries : [];
    return { entries, problem: null };
  } catch (error) {
    return { entries: [], problem: `allowlist is unparseable JSON: ${error.message}` };
  }
}

function main(argv) {
  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    console.error(error.message);
    return 2;
  }
  const version = readPinnedVersion(options.root);
  if (!version) {
    console.error(`Cannot read the pinned SurrealDB version from ${join(options.root, "config/versions.json")}`);
    return 2;
  }
  let cli;
  try {
    cli = resolveSurrealCli({ explicit: options.surreal, version });
  } catch (error) {
    console.error(error.message);
    return 2;
  }

  const extracted = [];
  const skipped = [];
  for (const path of rustFiles(join(options.root, "crates"))) {
    const relativePath = relative(options.root, path).replaceAll("\\", "/");
    try {
      const { extracted: found, skipped: dynamic } = extractFromRust(relativePath, readFileSync(path, "utf8"));
      extracted.push(...found);
      skipped.push(...dynamic);
    } catch (error) {
      console.error(`Cannot extract SurrealQL from ${relativePath}: ${error.message}`);
      return 1;
    }
  }

  const unique = new Map();
  for (const entry of extracted) {
    const key = entry.statement;
    if (!unique.has(key)) unique.set(key, { statement: key, locations: [] });
    unique.get(key).locations.push(`${entry.file}:${entry.line}`);
  }
  const statements = [...unique.values()];

  if (!statements.length) {
    console.error(`No complete SurrealQL statement literals found under ${join(options.root, "crates")} (${skipped.length} dynamic argument(s) skipped); a filter that matches nothing is a failure, never a pass.`);
    return 1;
  }

  const workRoot = mkdtempSync(join(tmpdir(), "phoenix-rust-surrealql-"));
  let results;
  try {
    results = validateStatements(statements, cli, workRoot);
  } catch (error) {
    console.error(error.message);
    return 1;
  } finally {
    rmSync(workRoot, { recursive: true, force: true, maxRetries: 3 });
  }

  const { entries: allowEntries, problem: allowParseProblem } = readAllowlist(options.allowlist);
  const allowByHash = new Map();
  const allowProblems = allowParseProblem ? [allowParseProblem] : [];
  for (const entry of allowEntries) {
    const hash = entry && typeof entry.sha256 === "string" ? entry.sha256.toLowerCase() : "";
    const reason = entry && typeof entry.reason === "string" ? entry.reason.trim() : "";
    if (!/^[0-9a-f]{64}$/.test(hash) || !reason) {
      allowProblems.push(`allowlist entry without a valid sha256 and reason: ${JSON.stringify(entry).slice(0, 160)}`);
      continue;
    }
    allowByHash.set(hash, { ...entry, reason });
  }
  const allowProblem = allowProblems.length ? allowProblems.join("; ") : null;

  const valid = [];
  const known = [];
  const failures = [];
  const allowSeen = new Set();
  for (const entry of statements) {
    const hash = statementHash(entry.statement);
    const result = results.get(entry);
    if (result?.valid) {
      valid.push(entry);
      continue;
    }
    const allow = allowByHash.get(hash);
    if (allow) {
      allowSeen.add(hash);
      known.push({ ...entry, hash, reason: String(allow.reason ?? "") });
      continue;
    }
    failures.push({ ...entry, hash, error: result?.error ?? "not validated" });
  }
  const stale = [...allowByHash.keys()].filter((hash) => !allowSeen.has(hash));

  const summary = {
    surreal_version: cli.version,
    surreal_executable: cli.executable,
    allowlist: options.allowlist,
    call_sites: extracted.length,
    unique_statements: statements.length,
    dynamic_arguments: skipped.length,
    valid: valid.length,
    known_allowlisted: known.length,
    failures: failures.length,
    stale_allowlist_entries: stale.length,
  };

  if (options.json) {
    console.log(JSON.stringify({
      summary,
      failures: failures.map((entry) => ({ hash: entry.hash, locations: entry.locations, error: entry.error, statement: entry.statement })),
      known: known.map((entry) => ({ hash: entry.hash, locations: entry.locations, reason: entry.reason })),
      stale_allowlist_hashes: stale,
    }, null, 2));
  } else {
    console.log(`Rust-embedded SurrealQL (SurrealDB ${cli.version.trim()}, ${cli.executable})`);
    console.log(`  ${extracted.length} literal call site(s), ${statements.length} unique statement(s), ${skipped.length} dynamic argument(s) skipped`);
    console.log(`  ${valid.length} valid, ${known.length} known-allowlisted, ${failures.length} failure(s)`);
    for (const entry of known) {
      console.log(`  KNOWN  ${entry.hash.slice(0, 12)}  ${entry.locations.join(", ")}`);
      console.log(`         ${entry.reason}`);
    }
    for (const entry of failures) {
      console.log(`  FAIL   ${entry.hash.slice(0, 12)}  ${entry.locations.join(", ")}`);
      console.log(`         ${entry.statement.split("\n")[0].slice(0, 160)}`);
      console.log(`         ${entry.error.split("\n")[0]}`);
    }
    for (const hash of stale) {
      console.log(`  NOTE   allowlist entry no longer matches an invalid statement; prune it: ${hash}`);
    }
    if (allowProblem) console.log(`  FAIL   ${allowProblem}`);
    console.log(`  Allowlist: ${options.allowlist}`);
  }
  if (allowProblem || failures.length) return 1;
  return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
