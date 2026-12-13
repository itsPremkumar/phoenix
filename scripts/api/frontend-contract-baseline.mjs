#!/usr/bin/env node
/**
 * Regenerate frontend/tests/support/api-contract-baseline.json.
 *
 * The baseline lists frontend API paths that the endpoint manifest does not
 * serve (dynamic builders, UI-only paths, plugin namespaces already filtered).
 * Review every entry before accepting an update: a new entry usually means a
 * dead or renamed client path.
 *
 * Usage: node scripts/api/frontend-contract-baseline.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  extractApiPaths,
  matchesManifestPath,
  normalizePath,
} from '../../frontend/tests/support/api-path.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const FRONTEND_SRC = path.join(ROOT, 'frontend', 'src');
const MANIFEST = path.join(ROOT, 'qa', 'endpoint-manifest.json');
const OUT = path.join(ROOT, 'frontend', 'tests', 'support', 'api-contract-baseline.json');

function walk(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, acc);
    else if (/\.(ts|tsx)$/.test(entry.name)) acc.push(full);
  }
  return acc;
}

const manifestPaths = JSON.parse(fs.readFileSync(MANIFEST, 'utf8')).endpoints.map((entry) => entry.path);
const unmatched = new Set();
for (const file of walk(FRONTEND_SRC)) {
  for (const raw of extractApiPaths(fs.readFileSync(file, 'utf8'))) {
    const normalized = normalizePath(raw);
    if (normalized.startsWith('/plugins/')) continue;
    if (manifestPaths.some((manifestPath) => matchesManifestPath(normalized, manifestPath))) continue;
    unmatched.add(normalized);
  }
}

const document = {
  $comment:
    'Frontend API paths not served by qa/endpoint-manifest.json. Regenerate with ' +
    'node scripts/api/frontend-contract-baseline.mjs after reviewing every change.',
  unmatched: [...unmatched].sort(),
};
fs.writeFileSync(OUT, `${JSON.stringify(document, null, 2)}\n`, 'utf8');
console.log(`Wrote ${path.relative(ROOT, OUT)} with ${document.unmatched.length} entries.`);
