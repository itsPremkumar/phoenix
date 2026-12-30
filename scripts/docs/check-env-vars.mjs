#!/usr/bin/env node
/**
 * Check that every project-owned environment variable read in Rust source is
 * documented in the operator template or the current documentation.
 *
 * Usage:
 *   node scripts/docs/check-env-vars.mjs            # report
 *   node scripts/docs/check-env-vars.mjs --check    # exit 1 when undocumented
 *
 * Environment names are read from `env::var("NAME")`, from `env::var(CONST)`
 * where `CONST` is a `&str` constant, and from the `non_empty_var` /
 * `non_empty_env` helpers. Only PHOENIX_* and SURREAL_* names are checked.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listTrackedFiles } from './tracked-files.mjs';
import { walkFiles } from '../lib/fs-walk.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const PROJECT_PREFIX = /^(PHOENIX|SURREAL)_/;
const HISTORICAL = /^docs\/(superpowers|consolidation|reviews)\//;
const BASELINE_PATH = 'config/env-var-baseline.json';

/**
 * Variables read only by tests or local harnesses, with the reason they need
 * no operator documentation.
 */
const TEST_ONLY = new Map([
  ['PHOENIX_TEST_SURREAL_ENDPOINT', 'test harness only; documented in docs/development/TESTING.md'],
  ['PHOENIX_TEST_SURREAL_PORT', 'test harness only; documented in docs/development/TESTING.md'],
  ['PHOENIX_MANAGED_CHILD_FIXTURE', 'supervisor integration-test child fixture only'],
  ['PHOENIX_ORPHAN_RECOVERY_FIXTURE', 'supervisor orphan-recovery test child fixture only'],
  ['PHOENIX_PROJECT_ROOT', 'verification tooling project-root fallback; not operator config'],
]);

/** Project-owned environment variable names read in one Rust source text. */
export function findEnvVars(source) {
  const constants = new Map();
  for (const match of source.matchAll(/const\s+([A-Z0-9_]+)\s*:\s*&str\s*=\s*"([A-Z][A-Z0-9_]*)"/g)) {
    constants.set(match[1], match[2]);
  }
  const names = new Set();
  for (const match of source.matchAll(/env::var(?:_os)?\(\s*(?:"([A-Z0-9_]+)"|([A-Z0-9_]+))\s*\)/g)) {
    const name = match[1] ?? constants.get(match[2]);
    if (name && PROJECT_PREFIX.test(name)) names.add(name);
  }
  for (const match of source.matchAll(/(?:non_empty_var|non_empty_env)\(\s*"([A-Z0-9_]+)"\s*\)/g)) {
    if (PROJECT_PREFIX.test(match[1])) names.add(match[1]);
  }
  return names;
}

/** Names from `names` that the documentation corpus never mentions. */
export function undocumented(names, corpus) {
  return [...names].filter((name) => !corpus.includes(name)).sort();
}

function main() {
  const check = process.argv.includes('--check');
  const writeBaseline = process.argv.includes('--write-baseline');
  const names = new Set();
  const trackedFiles = listTrackedFiles(ROOT);
  const rustFiles = walkFiles(ROOT, 'ci-gate', {
    subdir: 'crates',
    maxDepth: Infinity,
    excludedDirs: [],
    extensions: ['.rs'],
    includeSymlinkEntries: true,
    pathFilter: (rel) => trackedFiles.has(rel),
  });
  for (const file of rustFiles) {
    const rel = path.relative(ROOT, file).split(path.sep).join('/');
    for (const name of findEnvVars(fs.readFileSync(path.join(ROOT, rel), 'utf8'))) names.add(name);
  }
  const currentDocs = walkFiles(ROOT, 'ci-gate', {
    subdir: 'docs',
    maxDepth: Infinity,
    excludedDirs: [],
    extensions: ['.md'],
    includeSymlinkEntries: true,
    pathFilter: (rel) => !HISTORICAL.test(rel),
  });
  const corpus = [
    'phoenix.toml.example',
    ...fs.readdirSync(ROOT).filter((f) => f.endsWith('.md')),
    ...currentDocs.map((file) => path.relative(ROOT, file).split(path.sep).join('/')),
  ]
    .map((rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8'))
    .join('\n');

  const undocumentedNames = undocumented(names, corpus).filter((name) => !TEST_ONLY.has(name));
  const baselineFile = path.join(ROOT, BASELINE_PATH);
  const baseline = fs.existsSync(baselineFile)
    ? JSON.parse(fs.readFileSync(baselineFile, 'utf8')).baseline ?? []
    : [];

  if (writeBaseline) {
    const document = {
      $comment:
        'Undocumented PHOENIX_*/SURREAL_* environment variables at the time this ratchet was recorded. ' +
        'The check fails on any NEW name; remove entries as they are documented or excluded as test-only.',
      baseline: undocumentedNames,
    };
    fs.writeFileSync(baselineFile, `${JSON.stringify(document, null, 2)}\n`, 'utf8');
    console.log(`Wrote ${BASELINE_PATH} with ${undocumentedNames.length} entries.`);
    return;
  }

  const newNames = undocumentedNames.filter((name) => !baseline.includes(name));
  const resolved = baseline.filter((name) => !undocumentedNames.includes(name));
  console.log(
    `${names.size} project environment variable(s) read; ${undocumentedNames.length} undocumented ` +
      `(${baseline.length} baselined, ${newNames.length} new).`,
  );
  if (resolved.length) {
    console.log(`No longer undocumented (remove from the baseline): ${resolved.join(', ')}`);
  }
  if (newNames.length === 0) return;
  console.log('New undocumented variables:');
  for (const name of newNames) console.log(`  - ${name}`);
  if (check) {
    console.error(
      '\nDocument each variable in phoenix.toml.example or docs/user/CONFIGURATION.md, ' +
        'add it to TEST_ONLY in scripts/docs/check-env-vars.mjs with a reason, ' +
        `or update ${BASELINE_PATH} deliberately.`,
    );
    process.exit(1);
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
