#!/usr/bin/env node
/**
 * Generate frontend/src/lib/generated/protocol.ts from config/protocol.json.
 *
 * Usage:
 *   node scripts/protocol/generate-protocol.mjs           # rewrite
 *   node scripts/protocol/generate-protocol.mjs --check   # fail if out of date
 *
 * The generated names are a wire/storage contract: changing a value strands
 * data written under the old key, so this file is regenerated deliberately.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const SOURCE = 'config/protocol.json';
const TARGET = 'frontend/src/lib/generated/protocol.ts';

/** Render the contract module. Exported for the unit test. */
export function renderProtocol(protocol) {
  const { storageKeys, invite, sseKeys } = protocol;
  return [
    '// Generated from config/protocol.json — do not edit',
    '',
    '/**',
    ' * Wire/storage contract constants generated from `config/protocol.json`.',
    ' *',
    ' * These names are deliberately stable: changing any value would strand data',
    ' * already written under the old key or break an existing invite/SSE consumer.',
    ' * Regenerate this file when the protocol config changes; never hand-edit it.',
    ' */',
    '',
    '/** IndexedDB database name for the in-memory chat history mirror. */',
    `export const HISTORY_STORAGE_KEY = ${JSON.stringify(storageKeys.history)};`,
    '',
    "/** localStorage key holding the operator's own display name. */",
    `export const OPERATOR_NAME_STORAGE_KEY = ${JSON.stringify(storageKeys.operatorName)};`,
    '',
    '/** localStorage key holding the light/dark/system preference. */',
    `export const THEME_STORAGE_KEY = ${JSON.stringify(storageKeys.themeMode)};`,
    '',
    '/** localStorage key holding the comfortable/compact density preference. */',
    `export const DENSITY_STORAGE_KEY = ${JSON.stringify(storageKeys.density)};`,
    '',
    '/** URI scheme used by connect invites. */',
    `export const INVITE_URI_SCHEME = ${JSON.stringify(invite.uriScheme)};`,
    '',
    '/** SSE payload keys carrying tool metadata and tool receipts. */',
    `export const SSE_TOOL_META_KEY = ${JSON.stringify(sseKeys.toolMeta)};`,
    `export const SSE_TOOL_RECEIPT_KEY = ${JSON.stringify(sseKeys.toolReceipt)};`,
    '',
  ].join('\n');
}

function main() {
  const check = process.argv.includes('--check');
  const protocol = JSON.parse(fs.readFileSync(path.join(ROOT, SOURCE), 'utf8').replace(/^\uFEFF/, ''));
  const rendered = renderProtocol(protocol);
  const target = path.join(ROOT, TARGET);
  if (check) {
    const current = fs.existsSync(target) ? fs.readFileSync(target, 'utf8') : '';
    if (current !== rendered) {
      console.error(`${TARGET} is out of date; run node scripts/protocol/generate-protocol.mjs`);
      process.exit(1);
    }
    console.log(`${TARGET} is current.`);
    return;
  }
  fs.writeFileSync(target, rendered, 'utf8');
  console.log(`Wrote ${TARGET}.`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
