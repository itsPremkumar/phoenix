#!/usr/bin/env node
/**
 * Inventory endpoint/version literals and classify each one.
 *
 * Usage:
 *   node scripts/centralization/inventory-literals.mjs            # full JSON
 *   node scripts/centralization/inventory-literals.mjs --check    # fail on violations
 *
 * Classification:
 *   authority  - the owning config file (config/versions.json, config/endpoints.json)
 *   generated  - files written by a generator from an authority
 *   intentional- test paths/fixtures, inline #[cfg(test)] code, or an allowlist entry
 *                (config/centralization-exceptions.json, one reason per entry)
 *   violation  - anything else: a topology port, host or version literal that
 *                duplicates an authority without a documented reason
 *
 * The inline-test detection is a brace-matching heuristic over Rust source
 * (it understands strings and comments, not raw strings or char literals).
 * When it guesses wrong, the allowlist is where the exception is recorded.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { walkFiles } from '../lib/fs-walk.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const VERSIONS_PATH = 'config/versions.json';
const ENDPOINTS_PATH = 'config/endpoints.json';
const ALLOWLIST_PATH = 'config/centralization-exceptions.json';

const AUTHORITY = new Set([VERSIONS_PATH, ENDPOINTS_PATH, 'config/providers.toml', 'config/models.toml']);
const GENERATED = [
  'docs/STATUS.md',
  'qa/status.json',
  'docs/PROJECT_FACTS.json',
  '.endpoints.env',
];
const HOST_PATTERN = /(?:127\.0\.0\.1|localhost|0\.0\.0\.0):(\d{2,5})/g;
const MACHINE_PATH_PATTERN = /\b[A-Za-z]:(?:\/(?!\/)[^\s"'`]*|\\\\[^\s"'`]*|\\(?!(?:n|t|r|0)(?![A-Za-z0-9]))[^\s"'`]*)|(?:\/(?:home|Users)\/[A-Za-z0-9._-]+\/)/g;
const SECRET_PATTERN = /\b(?:sk-or-v1-[0-9a-fA-F]{20,}|sk-[A-Za-z0-9_-]{20,}|ghp_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})\b/g;
const VERSION_KEYS = ['rust', 'node', 'bun', 'surrealdb'];

const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function globMatch(pattern, value) {
  if (!pattern.includes('*')) return pattern === value;
  const source = pattern.split('*').map(escapeRegExp).join('.*');
  return new RegExp(`^${source}$`).test(value);
}

function isGenerated(relPath) {
  return GENERATED.includes(relPath) || relPath.startsWith('config/generated/');
}

function isTestPath(relPath) {
  return (
    /^(tests|frontend\/tests)\//.test(relPath) ||
    /\/tests?\//.test(relPath) ||
    /\/fixtures\//.test(relPath) ||
    /\.(test|spec)\.(mjs|js|ts|tsx)$/.test(relPath) ||
    /_tests?\.rs$/.test(relPath)
  );
}

function skipString(text, start) {
  let i = start + 1;
  while (i < text.length) {
    if (text[i] === '\\') {
      i += 2;
      continue;
    }
    if (text[i] === '"') return i + 1;
    i += 1;
  }
  return i;
}

/** Skip one Rust token that can contain braces, or return -1. */
function skipToken(text, i) {
  const c = text[i];
  if (c === '"') return skipString(text, i);
  if (c === '/' && text[i + 1] === '/') {
    const newline = text.indexOf('\n', i);
    return newline === -1 ? text.length : newline;
  }
  if (c === '/' && text[i + 1] === '*') {
    const end = text.indexOf('*/', i + 2);
    return end === -1 ? text.length : end + 2;
  }
  if (c === "'") {
    const charLiteral = /^'(?:\\.|[^\\'])'/.exec(text.slice(i));
    if (charLiteral) return i + charLiteral[0].length;
    return -1;
  }
  if ((c === 'r' || (c === 'b' && text[i + 1] === 'r')) && /^b?r#*"/.test(text.slice(i))) {
    const head = /^b?r(#*)"/.exec(text.slice(i));
    if (head) {
      const open = i + head[0].length;
      const close = text.indexOf(`"${head[1]}`, open);
      return close === -1 ? text.length : close + 1 + head[1].length;
    }
  }
  if (c === 'b' && text[i + 1] === '"') return skipString(text, i + 1);
  return -1;
}

function matchBrace(text, open) {
  let depth = 0;
  let i = open;
  while (i < text.length) {
    const skipped = skipToken(text, i);
    if (skipped !== -1) {
      i = skipped;
      continue;
    }
    const c = text[i];
    if (c === '{') depth += 1;
    else if (c === '}') {
      depth -= 1;
      if (depth === 0) return i;
    }
    i += 1;
  }
  return -1;
}

/**
 * Byte ranges of test code: `#[cfg(test)]` blocks and `#[test]` /
 * `#[tokio::test]` function bodies, found by brace matching.
 */
export function testRanges(text) {
  const ranges = [];
  for (const match of text.matchAll(/#\[(?:cfg\(test\)|test|tokio::test[^\]]*)\]/g)) {
    const brace = text.indexOf('{', match.index + match[0].length);
    if (brace === -1) continue;
    const end = matchBrace(text, brace);
    if (end !== -1) ranges.push([brace, end]);
  }
  return ranges;
}

function classify(relPath, kind, value, index, ranges, allowlist) {
  if (AUTHORITY.has(relPath)) return 'authority';
  if (kind === 'connect' && relPath === 'crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs') {
    return 'authority';
  }
  if (isGenerated(relPath)) return 'generated';
  if (isTestPath(relPath)) return 'intentional';
  if (ranges.some(([start, end]) => index >= start && index <= end)) return 'intentional';
  const allowed = allowlist.some(
    (entry) =>
      globMatch(entry.path, relPath) &&
      entry.kind === kind &&
      (entry.value === '*' || entry.value === value) &&
      typeof entry.reason === 'string' &&
      entry.reason.trim().length > 0,
  );
  return allowed ? 'intentional' : 'violation';
}

/**
 * Scan one file's text.
 * @returns {Array<{file: string, line: number, kind: 'host'|'version', value: string, classification: string}>}
 */
export function scanText(relPath, text, { versions = {}, allowlist = [] } = {}) {
  const ranges = relPath.endsWith('.rs') ? testRanges(text) : [];
  const entries = [];
  const lineAt = (index) => text.slice(0, index).split('\n').length;

  for (const match of text.matchAll(HOST_PATTERN)) {
    entries.push({
      file: relPath,
      line: lineAt(match.index),
      kind: 'host',
      value: match[0],
      classification: classify(relPath, 'host', match[0], match.index, ranges, allowlist),
    });
  }
  for (const key of VERSION_KEYS) {
    const version = versions[key];
    if (!version) continue;
    const pattern = new RegExp(`(?<![\\w.])${escapeRegExp(version)}(?![\\w.])`, 'g');
    for (const match of text.matchAll(pattern)) {
      entries.push({
        file: relPath,
        line: lineAt(match.index),
        kind: 'version',
        value: version,
        classification: classify(relPath, 'version', version, match.index, ranges, allowlist),
      });
    }
  }
  for (const match of text.matchAll(/surrealdb::engine::any::connect/g)) {
    entries.push({
      file: relPath,
      line: lineAt(match.index),
      kind: 'connect',
      value: 'surrealdb::engine::any::connect',
      classification: classify(relPath, 'connect', match[0], match.index, ranges, allowlist),
    });
  }
  for (const [kind, pattern] of [
    ['machine-path', MACHINE_PATH_PATTERN],
    ['secret', SECRET_PATTERN],
  ]) {
    for (const match of text.matchAll(pattern)) {
      entries.push({
        file: relPath,
        line: lineAt(match.index),
        kind,
        value: match[0],
        classification: classify(relPath, kind, match[0], match.index, ranges, allowlist),
      });
    }
  }
  return entries;
}

/* -------------------------------------------------------------------- CLI */

function walk(dir, filter) {
  const excluded = (rel) => rel.includes('/vendor/') || rel.includes('node_modules') || rel.includes('/target/');
  const files = walkFiles(ROOT, 'ci-gate', {
    subdir: dir,
    maxDepth: Infinity,
    excludedDirs: [],
    includeSymlinkEntries: true,
    directoryFilter: (rel) => !excluded(rel),
    pathFilter: (rel) => !excluded(rel) && filter(rel),
  });
  return files.map((file) => path.relative(ROOT, file).split(path.sep).join('/'));
}

function scanPaths() {
  return [
    ...walk('crates', (p) => p.endsWith('.rs')),
    ...walk('powershell', (p) => p.endsWith('.ps1')),
    ...walk('scripts', (p) => p.endsWith('.mjs')),
    ...walk('frontend/src', (p) => /\.(ts|tsx|js|mjs)$/.test(p)),
    ...walk('frontend/public', (p) => /\.(html|xml|css|json)$/.test(p)),
    ...walk('config', (p) => /\.(json|toml)$/.test(p)),
    ...walk('.github', (p) => /\.(yml|yaml)$/.test(p)),
    ...walk('deploy', (p) => /\.(yml|yaml|toml|sh|json)$/.test(p)),
    ...walk('apps', (p) => /\.(cs|ps1|rs|toml)$/.test(p)),
    'Cargo.toml',
    'rust-toolchain.toml',
    'frontend/package.json',
    'phoenix.toml.example',
    'install.sh',
    'setup.sh',
    'setup.ps1',
    'start.ps1',
    'dev-backend.ps1',
    'package-windows.ps1',
  ].filter((rel) => fs.existsSync(path.join(ROOT, rel)));
}

function main() {
  const check = process.argv.includes('--check');
  const parsedVersions = JSON.parse(fs.readFileSync(path.join(ROOT, VERSIONS_PATH), 'utf8').replace(/^\uFEFF/, ''));
  const allowlist = fs.existsSync(path.join(ROOT, ALLOWLIST_PATH))
    ? JSON.parse(fs.readFileSync(path.join(ROOT, ALLOWLIST_PATH), 'utf8').replace(/^\uFEFF/, '')).exceptions ?? []
    : [];
  const entries = [];
  for (const rel of scanPaths()) {
    if (rel === ALLOWLIST_PATH || rel.startsWith('scripts/centralization/')) continue;
    const text = fs.readFileSync(path.join(ROOT, rel), 'utf8');
    entries.push(...scanText(rel, text, { versions: parsedVersions, allowlist }));
  }
  const violations = entries.filter((entry) => entry.classification === 'violation');
  if (check) {
    if (violations.length) {
      console.error(`Centralization check failed: ${violations.length} unallowlisted literal(s).`);
      for (const v of violations) console.error(`  ${v.file}:${v.line}  ${v.kind} ${v.value}`);
      console.error(`\nMove each into its authority or record it in ${ALLOWLIST_PATH} with a reason.`);
      process.exit(1);
    }
    console.log(`Centralization check passed: ${entries.length} literals classified, 0 violations.`);
    return;
  }
  console.log(JSON.stringify({ entries, summary: { total: entries.length, violations: violations.length } }, null, 2));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
