/** Read-only persistence inventory. Static candidates are not behavioral proof. */
import { readFileSync, readdirSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = dirname(dirname(dirname(fileURLToPath(import.meta.url))));
const REFERENCE = "f44afabc62b1689d52dc373f4a92b31df0c25a2c^";

export function maskRust(text) {
  const out = text.split("");
  let i = 0;
  while (i < text.length) {
    const start = i;
    const tail = text.slice(i);
    let match;
    if (tail.startsWith("//")) {
      const end = text.indexOf("\n", i);
      i = end < 0 ? text.length : end;
    } else if (tail.startsWith("/*")) {
      let depth = 1;
      i += 2;
      while (i < text.length && depth) {
        if (text.startsWith("/*", i)) { depth++; i += 2; }
        else if (text.startsWith("*/", i)) { depth--; i += 2; }
        else i++;
      }
    } else if ((match = /^(?:br|r)(#*)"/.exec(tail))) {
      const close = `"${match[1]}`;
      const end = text.indexOf(close, i + match[0].length);
      i = end < 0 ? text.length : end + close.length;
    } else if (text[i] === '"') {
      i++;
      while (i < text.length) {
        if (text[i] === "\\") i += 2;
        else if (text[i++] === '"') break;
      }
    } else if ((match = /^'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])'/.exec(tail))) {
      i += match[0].length;
    } else {
      i++;
      continue;
    }
    for (let pos = start; pos < Math.min(i, text.length); pos++) {
      if (text[pos] !== "\n") out[pos] = " ";
    }
  }
  return out.join("");
}

function closing(mask, start, left, right) {
  let depth = 1;
  for (let pos = start + 1; pos < mask.length; pos++) {
    if (mask[pos] === left) depth++;
    else if (mask[pos] === right && --depth === 0) return pos;
  }
  throw new Error(`Unbalanced ${left} at ${start}`);
}

export function rustFunctions(text) {
  const mask = maskRust(text);
  const expression = /\b(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)\s*(?:<[^{};]*?>\s*)?\(/g;
  const rows = [];
  for (const match of mask.matchAll(expression)) {
    const argsEnd = closing(mask, match.index + match[0].length - 1, "(", ")");
    const boundary = /[;{]/.exec(mask.slice(argsEnd + 1));
    if (!boundary) continue;
    const bodyStart = argsEnd + 1 + boundary.index;
    const bodyEnd = mask[bodyStart] === "{" ? closing(mask, bodyStart, "{", "}") : bodyStart;
    rows.push({
      operation: match[1],
      line: text.slice(0, match.index).split("\n").length,
      signature: text.slice(match.index, bodyStart).trim().replace(/\s+/g, " "),
      body: text.slice(bodyStart, bodyEnd + 1),
    });
  }
  return rows;
}

function files(directory, suffix) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return files(path, suffix);
    return entry.isFile() && entry.name.endsWith(suffix) ? [path] : [];
  }).sort();
}

const read = (path) => readFileSync(path, "utf8");
const portable = (path) => relative(ROOT, path).replaceAll("\\", "/");

export function inventory({ reference = false } = {}) {
  // The storage layer was split into a crate family: the Store facade lives in
  // phoenix-storage-facade, the Surreal repositories in the *-repos members,
  // the DDL in phoenix-storage-schema and the memory contract in
  // phoenix-storage-contracts. All paths below address the current family.
  const facadePath = "crates/platform/storage/phoenix-storage-facade/src/compat/store/mod.rs";
  const facade = rustFunctions(read(join(ROOT, facadePath)));
  const names = new Set(facade.map((row) => row.operation));
  const callers = new Map();
  const native = new Map();
  const add = (map, name, site) => map.set(name, [...(map.get(name) ?? []), site]);
  for (const path of files(join(ROOT, "crates"), ".rs")) {
    const location = portable(path);
    const text = read(path);
    if (!/^crates\/platform\/storage\/phoenix-storage-facade\/src\/(contracts|records|compat)\//.test(location)) {
      for (const call of maskRust(text).matchAll(/\.\s*(\w+)\s*(?:::\s*<[^;{}]*?>\s*)?\(/g)) {
        if (names.has(call[1])) add(callers, call[1], `${location}:${text.slice(0, call.index).split("\n").length}`);
      }
    }
    if (/^crates\/platform\/storage\/phoenix-storage-[^/]+\/src\/repositories\//.test(location)) {
      for (const row of rustFunctions(text)) add(native, row.operation, `${location}:${row.line}`);
    }
  }
  const operations = facade.map((row) => ({
    operation: row.operation,
    facade: `${facadePath}:${row.line}`,
    signature: row.signature,
    status: /\bunavailable\("/.test(row.body) ? "unavailable" : "requires_behavior_verification",
    candidate_callers: callers.get(row.operation) ?? [],
    candidate_native_methods: native.get(row.operation) ?? [],
  }));
  const tables = new Map();
  const schema = files(join(ROOT, "crates/platform/storage/phoenix-storage-schema/src/schema"), ".rs").map(read).join("\n");
  for (const match of schema.matchAll(/DEFINE\s+TABLE\s+(?:(?:IF\s+NOT\s+EXISTS|OVERWRITE)\s+)?(\w+)/g)) {
    tables.set(match[1], (tables.get(match[1]) ?? 0) + 1);
  }
  const contract = read(join(ROOT, "crates/platform/storage/phoenix-storage-contracts/src/contracts/memory_repository.rs"));
  const macro = contract.split("memory_contract! {")[1] ?? "";
  const memoryNames = new Set([...macro.matchAll(/^\s*(\w+)\(&self/gm)].map((match) => match[1]));
  for (const row of rustFunctions(contract)) if (row.operation !== "scoped_to") memoryNames.add(row.operation);
  const dependencies = [];
  for (const path of [join(ROOT, "Cargo.toml"), ...files(join(ROOT, "crates"), "Cargo.toml")]) {
    read(path).split("\n").forEach((text, index) => {
      if (/\b(rusqlite|sqlx|turso|libsql|diesel|sqlite)\b/i.test(text)) {
        dependencies.push({ file: portable(path), line: index + 1, text: text.trim() });
      }
    });
  }
  const missing = operations.filter((row) => row.status === "unavailable");
  const report = {
    schema_version: 1,
    verification: "Static candidates only. Native method existence does not prove semantic parity.",
    summary: {
      facade_operations: facade.length,
      distinct_facade_operation_names: names.size,
      unavailable_operations: missing.length,
      unavailable_with_candidate_callers: missing.filter((row) => row.candidate_callers.length).length,
      memory_contracts_without_native_method: [...memoryNames].filter((name) => !native.has(name)).sort(),
      main_schema_unique_tables: tables.size,
      repeated_table_declarations: Object.fromEntries([...tables].filter(([, count]) => count > 1)),
      alternate_engine_dependency_references: dependencies.length,
    },
    operations,
    alternate_engine_dependencies: dependencies,
  };
  if (reference) {
    const paths = execFileSync("git", ["ls-tree", "-r", "--name-only", REFERENCE, "--", "crates/phoenix-storage/src"], { cwd: ROOT, encoding: "utf8" }).trim().split("\n");
    report.reference_operations = [];
    for (const path of paths) {
      if (!path.endsWith(".rs")) continue;
      const text = execFileSync("git", ["show", `${REFERENCE}:${path}`], { cwd: ROOT, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 });
      for (const row of rustFunctions(text)) {
        if (!row.signature.startsWith("pub ")) continue;
        report.reference_operations.push({
          operation: row.operation,
          reference: `${REFERENCE}:${path}:${row.line}`,
          signature: row.signature,
          current_facade_match: names.has(row.operation),
        });
      }
    }
    report.summary.reference_public_operations = report.reference_operations.length;
  }
  return report;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = new Set(process.argv.slice(2));
  const allowed = new Set(["--summary", "--missing-only", "--reference", "--require-complete"]);
  for (const arg of args) if (!allowed.has(arg)) throw new Error(`Unknown option ${arg}`);
  const report = inventory({ reference: args.has("--reference") });
  const output = args.has("--missing-only") ? report.operations.filter((row) => row.status === "unavailable") : args.has("--summary") ? report.summary : report;
  console.log(JSON.stringify(output, null, 2));
  const gaps = report.summary;
  if (args.has("--require-complete") && (gaps.unavailable_operations || gaps.memory_contracts_without_native_method.length || gaps.alternate_engine_dependency_references || Object.keys(gaps.repeated_table_declarations).length)) {
    process.exitCode = 1;
  }
}
