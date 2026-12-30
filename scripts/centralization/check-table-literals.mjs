#!/usr/bin/env node
/**
 * Ratchet for database table names written as string literals instead of the
 * constants in `phoenix-storage-schema::schema`.
 *
 * Usage:
 *   node scripts/centralization/check-table-literals.mjs                 # report
 *   node scripts/centralization/check-table-literals.mjs --check         # fail on regression
 *   node scripts/centralization/check-table-literals.mjs --write-baseline
 *
 * The baseline (`config/table-literal-baseline.json`) records the current count
 * per file. A file may only go down: migrate literals to `schema::<NAME>_TABLE`
 * and then rewrite the baseline.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { testRanges } from './inventory-literals.mjs';
import { walkFiles } from '../lib/fs-walk.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const SCHEMA_FILE = 'crates/platform/storage/phoenix-storage-schema/src/schema/mod.rs';
// Append-only migration history: checksum-verified and never edited, so
// scanning it would only create pressure to rewrite immutable SQL.
const MIGRATIONS_FILE = 'crates/platform/storage/phoenix-storage-schema/src/migrations.rs';
const BASELINE_PATH = 'config/table-literal-baseline.json';
const SCAN_DIR = 'crates/platform/storage';

/** Table-name constants defined in the schema module: constant name -> table. */
export function tableConstants(source) {
  const map = new Map();
  for (const match of source.matchAll(
    /pub const ([A-Z0-9_]+_TABLE)\s*:\s*&str\s*=\s*"([a-z0-9_]+)"/g,
  )) {
    map.set(match[1], match[2]);
  }
  return map;
}

/** Table names referenced inside string literals, with a per-constant count. */
export function tableReferences(source, tables) {
  const byTable = {};
  let total = 0;
  for (const match of source.matchAll(/"(?:[^"\\]|\\.)*"/gs)) {
    const literal = match[0].slice(1, -1);
    const sql = /\b(?:SELECT|FROM|UPDATE|INSERT|DELETE|DEFINE|CREATE|TABLE|INTO|JOIN|WHERE|UPSERT|RELATE)\b/i.test(literal);
    for (const [constant, table] of tables) {
      const occurrences = [...literal.matchAll(new RegExp(`\\b${table}\\b`, 'g'))].length;
      if (!occurrences) continue;
      // A generic table word ("session") also appears in prose and routes;
      // count it only when the literal IS the table name or looks like SQL.
      if (literal.trim() !== table && !sql) continue;
      byTable[constant] = (byTable[constant] ?? 0) + occurrences;
      total += occurrences;
    }
  }
  return { total, byTable };
}

/** Per-file counts that exceed the baseline (a missing baseline entry is 0). */
export function regressions(current, baseline) {
  const out = [];
  for (const [file, count] of Object.entries(current)) {
    const allowed = baseline[file] ?? 0;
    if (count > allowed) out.push(`${file}: ${count} > ${allowed}`);
  }
  return out.sort();
}

function maskTestRanges(source) {
  const chars = [...source];
  for (const [start, end] of testRanges(source)) {
    for (let i = start; i <= end && i < chars.length; i += 1) {
      if (chars[i] !== '\n') chars[i] = ' ';
    }
  }
  return chars.join('');
}

function main() {
  const check = process.argv.includes('--check');
  const writeBaseline = process.argv.includes('--write-baseline');
  const tables = tableConstants(fs.readFileSync(path.join(ROOT, SCHEMA_FILE), 'utf8'));
  if (tables.size === 0) throw new Error(`no table constants found in ${SCHEMA_FILE}`);

  const current = {};
  let total = 0;
  const files = walkFiles(ROOT, 'ci-gate', {
    subdir: SCAN_DIR,
    maxDepth: Infinity,
    excludedDirs: [],
    extensions: ['.rs'],
    includeSymlinkEntries: true,
    directoryFilter: (rel) => !rel.includes('/vendor/'),
    pathFilter: (rel) => !rel.includes('/vendor/') && rel !== SCHEMA_FILE && rel !== MIGRATIONS_FILE,
  });
  for (const file of files) {
    const rel = path.relative(ROOT, file).split(path.sep).join('/');
    const source = maskTestRanges(fs.readFileSync(path.join(ROOT, rel), 'utf8'));
    const { total: count } = tableReferences(source, tables);
    if (count) {
      current[rel] = count;
      total += count;
    }
  }

  const baselineFile = path.join(ROOT, BASELINE_PATH);
  if (writeBaseline) {
    const document = {
      $comment:
        'Table-name literals per file in storage crates (outside tests). Only ratchets down: ' +
        'migrate a literal to schema::<NAME>_TABLE and rewrite this baseline.',
      files: Object.fromEntries(Object.entries(current).sort(([a], [b]) => a.localeCompare(b))),
    };
    fs.writeFileSync(baselineFile, `${JSON.stringify(document, null, 2)}\n`, 'utf8');
    console.log(`Wrote ${BASELINE_PATH}: ${Object.keys(current).length} files, ${total} literals.`);
    return;
  }

  const baseline = fs.existsSync(baselineFile)
    ? JSON.parse(fs.readFileSync(baselineFile, 'utf8')).files ?? {}
    : {};
  const allowed = Object.values(baseline).reduce((sum, count) => sum + count, 0);
  console.log(
    `${tables.size} table constant(s); ${total} literal reference(s) in ${Object.keys(current).length} file(s) ` +
      `(baseline ${allowed}).`,
  );
  const bad = regressions(current, baseline);
  if (bad.length === 0) return;
  console.log('Files above baseline:');
  for (const line of bad) console.log(`  - ${line}`);
  if (check) {
    console.error(
      '\nUse the schema constants instead of table-name literals, or rewrite the baseline ' +
        'deliberately with --write-baseline.',
    );
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
