#!/usr/bin/env node
/**
 * Documentation quality gate.
 *
 * Checks, with no external dependencies:
 *   1. JSON documents parse (docs/index.json, docs/PROJECT_FACTS.json,
 *      docs/project-facts.schema.json).
 *   2. docs/PROJECT_FACTS.json satisfies the required shape in
 *      docs/project-facts.schema.json (a small built-in validator).
 *   3. Every relative Markdown link/image in current documentation resolves.
 *      Historical documents (bannered point-in-time records and the
 *      superpowers/consolidation/reviews trees) are skipped.
 *   4. Toolchain versions quoted in current docs agree with
 *      config/versions.json.
 *   5. Known-stale catalog numbers do not reappear in the headline docs.
 *   6. Every docs/index.json entry points at a real file.
 *
 * Usage: node scripts/docs/check-docs.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const errors = [];
const read = (rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8').replace(/^\uFEFF/, '');
const exists = (rel) => fs.existsSync(path.join(ROOT, rel));

function walk(dir, filter, acc = []) {
  for (const entry of fs.readdirSync(path.join(ROOT, dir), { withFileTypes: true })) {
    const rel = path.posix.join(dir, entry.name);
    if (entry.isDirectory()) walk(rel, filter, acc);
    else if (filter(rel)) acc.push(rel);
  }
  return acc;
}

/* ------------------------------------------------------------------ 1. JSON */
const jsonDocs = ['docs/index.json', 'docs/PROJECT_FACTS.json', 'docs/project-facts.schema.json'];
const parsed = {};
for (const rel of jsonDocs) {
  try {
    parsed[rel] = JSON.parse(read(rel));
  } catch (error) {
    errors.push(`${rel}: invalid JSON (${error.message})`);
  }
}

/* ------------------------------------------------- 2. PROJECT_FACTS schema */
function validate(node, schema, where) {
  if (!schema || typeof schema !== 'object') return;
  const kind = node === null ? 'null' : Array.isArray(node) ? 'array' : typeof node;
  if (schema.type) {
    const ok =
      (schema.type === 'object' && kind === 'object') ||
      (schema.type === 'array' && kind === 'array') ||
      (schema.type === 'string' && kind === 'string') ||
      (schema.type === 'boolean' && kind === 'boolean') ||
      (schema.type === 'integer' && Number.isInteger(node)) ||
      (schema.type === 'number' && kind === 'number');
    if (!ok) {
      errors.push(`${where}: expected ${schema.type}, got ${kind}`);
      return;
    }
  }
  if (schema.const !== undefined && node !== schema.const) {
    errors.push(`${where}: expected constant ${JSON.stringify(schema.const)}`);
  }
  if (typeof node === 'string' && schema.pattern && !new RegExp(schema.pattern, 'u').test(node)) {
    errors.push(`${where}: "${node}" does not match ${schema.pattern}`);
  }
  if (Array.isArray(node) && schema.items) node.forEach((item, i) => validate(item, schema.items, `${where}[${i}]`));
  if (node && typeof node === 'object' && !Array.isArray(node)) {
    for (const key of schema.required ?? []) {
      if (!(key in node)) errors.push(`${where}: missing required property "${key}"`);
    }
    for (const [key, sub] of Object.entries(schema.properties ?? {})) {
      if (key in node) validate(node[key], sub, `${where}.${key}`);
    }
  }
}
if (parsed['docs/PROJECT_FACTS.json'] && parsed['docs/project-facts.schema.json']) {
  validate(parsed['docs/PROJECT_FACTS.json'], parsed['docs/project-facts.schema.json'], 'PROJECT_FACTS');
}

/* ------------------------------------------------------- 3. Markdown links */
const HISTORICAL_TREES = /^docs\/(superpowers|consolidation|reviews)\//;
const HISTORICAL_BANNER = /point-in-time|historical record|historical snapshot|historical\/external/i;
const markdownFiles = [
  ...walk('docs', (p) => p.endsWith('.md')),
  ...fs.readdirSync(ROOT).filter((f) => f.endsWith('.md')),
];
let linksChecked = 0;
let linksSkippedFiles = 0;
for (const rel of markdownFiles) {
  if (HISTORICAL_TREES.test(rel)) continue;
  const text = read(rel);
  const head = text.split(/\r?\n/).slice(0, 8).join('\n');
  if (HISTORICAL_BANNER.test(head)) {
    linksSkippedFiles += 1;
    continue;
  }
  const dir = path.posix.dirname(rel);
  for (const match of text.matchAll(/!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g)) {
    const target = match[1].replace(/^<|>$/g, '');
    if (/^(https?:|mailto:|tel:|#)/.test(target)) continue;
    const withoutAnchor = target.split('#')[0];
    if (!withoutAnchor) continue;
    let decoded;
    try {
      decoded = decodeURIComponent(withoutAnchor);
    } catch {
      decoded = withoutAnchor;
    }
    const resolved = path.posix.normalize(path.posix.join(dir === '.' ? '' : dir, decoded));
    linksChecked += 1;
    if (!exists(resolved)) errors.push(`${rel}: broken link -> ${target}`);
  }
}

/* ------------------------------------------------------ 4. Version claims */
const versions = JSON.parse(read('config/versions.json'));
const VERSION_DOCS = [
  'README.md', 'llms.txt', 'llms-full.txt', 'docs/README.md', 'docs/GETTING_STARTED.md',
  'docs/user/INSTALLATION.md', 'docs/user/CONFIGURATION.md', 'docs/FEATURES.md', 'docs/FAQ.md',
];
const VERSION_PATTERNS = [
  [/\bSurrealDB[^\d\n]{0,40}(\d+\.\d+\.\d+)/g, versions.surrealdb, 'SurrealDB'],
  [/\bRust[^\d\n]{0,20}(\d+\.\d+\.\d+)/g, versions.rust, 'Rust'],
  [/\bNode(?:\.js)?[^\d\n]{0,20}(\d+\.\d+\.\d+)/g, versions.node, 'Node'],
  [/\bBun[^\d\n]{0,20}(\d+\.\d+\.\d+)/g, versions.bun, 'Bun'],
];
for (const rel of VERSION_DOCS) {
  if (!exists(rel)) continue;
  const text = read(rel);
  for (const [pattern, expected, label] of VERSION_PATTERNS) {
    for (const match of text.matchAll(pattern)) {
      const after = match.input[match.index + match[0].length] ?? '';
      if (/[.\d]/.test(after)) continue; // part of a longer number, e.g. 127.0.0.1
      if (match[1] !== expected) {
        errors.push(`${rel}: says ${label} ${match[1]}, but config/versions.json pins ${expected}`);
      }
    }
  }
}

/* ------------------------------------------------- 5. Known-stale ratchet */
const STALE_HEADLINES = ['README.md', 'llms.txt', 'docs/ARCHITECTURE.md'];
for (const rel of STALE_HEADLINES) {
  if (!exists(rel)) continue;
  read(rel).split(/\r?\n/).forEach((line, i) => {
    if (/(8,875|232 providers)/.test(line) && !/stale/i.test(line)) {
      errors.push(`${rel}:${i + 1}: known-stale catalog number without a "stale" marker: ${line.trim()}`);
    }
  });
}

/* ------------------------------------------------------- 6. index targets */
for (const doc of parsed['docs/index.json']?.documents ?? []) {
  if (!exists(doc.path)) errors.push(`docs/index.json: target missing -> ${doc.path}`);
}

/* ---------------------------------------------------------------- report */
if (errors.length) {
  console.error(`Documentation check failed (${errors.length} problem(s)):\n`);
  for (const error of errors) console.error(`  - ${error}`);
  process.exit(1);
}
console.log(
  `Documentation check passed: ${jsonDocs.length} JSON documents, ` +
    `${linksChecked} relative links in ${markdownFiles.length - linksSkippedFiles} current files ` +
    `(${linksSkippedFiles} historical files skipped), version claims, stale-number ratchet and index targets.`,
);
