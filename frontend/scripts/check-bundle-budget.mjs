// Bundle budget check for the frontend dist.
//
// Reads the built assets from dist/assets, groups them by logical chunk
// name (the Vite content hash is stripped), and compares each size and the
// JS/CSS totals against frontend/bundle-budget.json. Exit 0 within budget,
// exit 1 with an overage table otherwise.
//
// Usage:
//   node scripts/check-bundle-budget.mjs           # check
//   node scripts/check-bundle-budget.mjs --write   # record current sizes
//
// --write is the ratchet: it only ever records a deliberate, reviewed
// increase. A shrink is always recorded automatically on the next --write.
// The gzip column is informational; budgets are enforced on raw bytes so
// the numbers do not depend on the server serving precompressed files
// (phoenix-api serves .br/.gz siblings through ServeDir's precompressed
// support, but the budget stays runtime-independent).
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

const frontend = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const assetsDir = path.join(frontend, "dist", "assets");
const budgetPath = path.join(frontend, "bundle-budget.json");

/** `index-qXivHJce.js` -> `index.js`; `index-Dgb0JNbm.css` -> `index.css`. */
export function logicalName(file) {
  return file.replace(/-[A-Za-z0-9_-]{8}(\.[a-z0-9]+)$/, "$1");
}

/** Sum of sizes per logical chunk, plus per-kind totals. */
export function collectSizes(entries) {
  const chunks = new Map();
  const totals = { js: 0, css: 0, gzip_js: 0, gzip_css: 0 };
  for (const { name, bytes, gzip } of entries) {
    const logical = logicalName(name);
    const kind = logical.endsWith(".css") ? "css" : "js";
    const previous = chunks.get(logical) ?? { bytes: 0, gzip: 0, kind };
    chunks.set(logical, { bytes: previous.bytes + bytes, gzip: previous.gzip + gzip, kind });
    totals[kind] += bytes;
    totals[kind === "js" ? "gzip_js" : "gzip_css"] += gzip;
  }
  return {
    chunks: Object.fromEntries([...chunks.entries()].sort(([a], [b]) => a.localeCompare(b))),
    totals,
  };
}

/**
 * Compare collected sizes against a recorded budget.
 * Returns one row per chunk (including chunks that disappeared) and the
 * overage list that decides the exit code: an over-tolerance chunk, a new
 * chunk with no budget entry, or a total over budget.
 */
export function evaluateBudget(current, budget, tolerance = budget.tolerance_bytes ?? 0) {
  const overages = [];
  const rows = [];
  for (const [name, entry] of Object.entries(current.chunks)) {
    const allowed = budget.chunks?.[name];
    const status =
      allowed === undefined ? "new" : entry.bytes > allowed + tolerance ? "OVER" : "ok";
    if (status !== "ok") overages.push({ name, bytes: entry.bytes, allowed, status });
    rows.push({ name, bytes: entry.bytes, gzip: entry.gzip, allowed, status });
  }
  for (const [name, allowed] of Object.entries(budget.chunks ?? {})) {
    if (!(name in current.chunks)) rows.push({ name, bytes: 0, gzip: 0, allowed, status: "gone" });
  }
  rows.sort((a, b) => b.bytes - a.bytes);
  if (current.totals.js > (budget.total_js ?? 0) + tolerance) {
    overages.push({
      name: "total js",
      bytes: current.totals.js,
      allowed: budget.total_js,
      status: "OVER",
    });
  }
  if (current.totals.css > (budget.total_css ?? 0) + tolerance) {
    overages.push({
      name: "total css",
      bytes: current.totals.css,
      allowed: budget.total_css,
      status: "OVER",
    });
  }
  return { rows, overages };
}

const kib = (bytes) => `${(bytes / 1024).toFixed(1)} KiB`;

function readAssets() {
  if (!existsSync(assetsDir)) {
    console.error(`No built assets at ${assetsDir}; run \`bun run build\` first.`);
    process.exit(1);
  }
  return readdirSync(assetsDir)
    .filter((name) => /\.(js|css)$/.test(name))
    .map((name) => {
      const content = readFileSync(path.join(assetsDir, name));
      return { name, bytes: content.length, gzip: gzipSync(content).length };
    });
}

function main() {
  const write = process.argv.includes("--write");
  const current = collectSizes(readAssets());
  if (write) {
    const budget = {
      // Ratchet record: checked in, reviewed like code. Update only with
      // --write after a deliberate change, and never to silence a regression.
      tolerance_bytes: 1024,
      total_js: current.totals.js,
      total_css: current.totals.css,
      chunks: Object.fromEntries(
        Object.entries(current.chunks).map(([name, entry]) => [name, entry.bytes]),
      ),
    };
    writeFileSync(budgetPath, `${JSON.stringify(budget, null, 2)}\n`);
    console.log(
      `Recorded bundle budget: JS ${kib(current.totals.js)}, CSS ${kib(current.totals.css)}, ${Object.keys(current.chunks).length} chunks.`,
    );
    return 0;
  }
  if (!existsSync(budgetPath)) {
    console.error("No bundle-budget.json; run with --write to record the baseline.");
    return 1;
  }
  const budget = JSON.parse(readFileSync(budgetPath, "utf8"));
  const { rows, overages } = evaluateBudget(current, budget);
  for (const row of rows) {
    const gzip = row.gzip === 0 ? "-" : kib(row.gzip);
    const allowed = row.allowed === undefined ? "-" : kib(row.allowed);
    console.log(
      `${row.status.padEnd(4)} ${row.name.padEnd(40)} ${kib(row.bytes).padStart(10)}  gzip ${gzip.padStart(10)}  budget ${allowed.padStart(10)}`,
    );
  }
  console.log(
    `\nJS total ${kib(current.totals.js)} (gzip ${kib(current.totals.gzip_js)}), CSS total ${kib(current.totals.css)} (gzip ${kib(current.totals.gzip_css)})`,
  );
  if (overages.length > 0) {
    console.error(`\nBundle budget exceeded by ${overages.length} item(s):`);
    for (const { name, bytes, allowed, status } of overages) {
      const limit =
        allowed === undefined ? "no budget entry" : kib(allowed + (budget.tolerance_bytes ?? 0));
      console.error(
        `  ${status === "new" ? "new chunk" : "over"}: ${name} ${kib(bytes)} > ${limit}`,
      );
    }
    console.error("Remove the growth, or run --write for a reviewed budget increase.");
    return 1;
  }
  console.log("Bundle within budget.");
  return 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.exitCode = main();
}
