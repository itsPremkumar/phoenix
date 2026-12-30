// Precompress the built frontend for HTTP transfer.
//
// The gateway serves frontend/dist through tower-http ServeDir with
// precompressed_br()/precompressed_gzip(), so every text asset gets a
// `<file>.br` (Brotli, quality 11) and `<file>.gz` (gzip, level 9) sibling.
// First-load transfer drops from ~3.4 MB raw to ~1 MB gzip / ~0.7 MB Brotli.
//
// vite.config.ts calls precompressDirectory from writeBundle on every build,
// including `vite build --watch`, so a fresh asset never sits next to a stale
// compressed sibling that the backend would happily serve. Re-running is
// idempotent: a sibling newer than its source is left alone.
//
// Usage:
//   node scripts/precompress.mjs
// honors PHOENIX_FRONTEND_VERIFY_DIST like vite.config.ts, resolved against
// this frontend directory.
import {
  existsSync,
  readdirSync,
  readFileSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";

const frontend = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const COMPRESSIBLE = new Set([
  ".js",
  ".css",
  ".html",
  ".json",
  ".svg",
  ".txt",
  ".xml",
  ".webmanifest",
]);
const MINIMUM_BYTES = 1024;
const BROTLI_OPTIONS = { params: { [constants.BROTLI_PARAM_QUALITY]: 11 } };
const GZIP_OPTIONS = { level: 9 };
const VARIANTS = [
  { kind: "br", suffix: ".br", compress: (source) => brotliCompressSync(source, BROTLI_OPTIONS) },
  { kind: "gz", suffix: ".gz", compress: (source) => gzipSync(source, GZIP_OPTIONS) },
];

/** Yield every regular file below `directory` (symlinks are not followed). */
function* filesUnder(directory) {
  const entries = readdirSync(directory, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name, "en"),
  );
  for (const entry of entries) {
    const target = path.join(directory, entry.name);
    if (entry.isDirectory()) yield* filesUnder(target);
    else if (entry.isFile()) yield target;
  }
}

/**
 * Write .br/.gz siblings for the compressible text assets under `directory`.
 *
 * A sibling is written only when it is smaller than its source, and only when
 * it is missing or older than the source (mtime), which keeps rebuilds cheap
 * and repeated runs a no-op. A stale sibling that no longer pays off is
 * removed so the backend cannot serve outdated bytes.
 */
export function precompressDirectory(directory) {
  if (!existsSync(directory) || !statSync(directory).isDirectory()) {
    throw new Error(`Cannot precompress ${directory}: not a built frontend directory`);
  }
  const summary = {
    sources: 0,
    small: 0,
    written: { br: 0, gz: 0 },
    current: { br: 0, gz: 0 },
    incompressible: { br: 0, gz: 0 },
    removed: 0,
    bytes: { before: 0, br: 0, gz: 0 },
  };
  for (const file of filesUnder(directory)) {
    if (!COMPRESSIBLE.has(path.extname(file).toLowerCase())) continue;
    summary.sources += 1;
    const source = statSync(file);
    if (source.size < MINIMUM_BYTES) {
      summary.small += 1;
      continue;
    }
    const content = readFileSync(file);
    let countedBefore = false;
    for (const { kind, suffix, compress } of VARIANTS) {
      const target = file + suffix;
      if (existsSync(target) && statSync(target).mtimeMs >= source.mtimeMs) {
        summary.current[kind] += 1;
        continue;
      }
      const compressed = compress(content);
      if (compressed.length >= content.length) {
        if (existsSync(target)) {
          unlinkSync(target);
          summary.removed += 1;
        }
        summary.incompressible[kind] += 1;
        continue;
      }
      writeFileSync(target, compressed);
      summary.written[kind] += 1;
      summary.bytes[kind] += compressed.length;
      if (!countedBefore) {
        summary.bytes.before += content.length;
        countedBefore = true;
      }
    }
  }
  return summary;
}

function report(directory, summary) {
  const kib = (bytes) => `${(bytes / 1024).toFixed(1)} KiB`;
  const wrote = summary.written.br + summary.written.gz;
  const transfer =
    wrote === 0
      ? "nothing to rewrite"
      : `${kib(summary.bytes.before)} source -> br ${kib(summary.bytes.br)}, gzip ${kib(summary.bytes.gz)}`;
  console.log(
    `precompress - ${directory}\n` +
      `  ${summary.sources} text asset(s): wrote ${summary.written.br} .br + ${summary.written.gz} .gz, ` +
      `${summary.current.br + summary.current.gz} already current, ` +
      `${summary.incompressible.br + summary.incompressible.gz} incompressible, ` +
      `${summary.small} below ${MINIMUM_BYTES} B, ${summary.removed} stale removed\n` +
      `  ${transfer}`,
  );
}

function main() {
  const directory = path.resolve(frontend, process.env.PHOENIX_FRONTEND_VERIFY_DIST ?? "dist");
  report(directory, precompressDirectory(directory));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main();
  } catch (error) {
    console.error(`precompress - ${error instanceof Error ? error.message : String(error)}`);
    process.exitCode = 1;
  }
}
