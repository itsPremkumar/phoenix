import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import { scanText, testRanges } from './inventory-literals.mjs';

// Read the authority so the fixture cannot drift from the real pins.
const versions = JSON.parse(readFileSync(new URL('../../config/versions.json', import.meta.url), 'utf8'));
const allowlist = [
  {
    path: 'crates/platform/security/phoenix-security/src/ssrf.rs',
    kind: 'host',
    value: '127.0.0.1:3128',
    reason: 'documented proxy topology used by the SSRF policy tests',
  },
];

test('a topology port in production code is a violation', () => {
  const entries = scanText('crates/demo/src/lib.rs', 'let u = "ws://127.0.0.1:8000";', { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'host');
  assert.equal(entries[0].value, '127.0.0.1:8000');
  assert.equal(entries[0].classification, 'violation');
  assert.equal(entries[0].line, 1);
});

test('a topology port in a test path is intentional', () => {
  const entries = scanText('crates/demo/tests/store.rs', 'connect("ws://127.0.0.1:8000")', { versions, allowlist });
  assert.equal(entries[0].classification, 'intentional');
});

test('inline cfg(test) modules are treated as test code', () => {
  const text = [
    'fn production() {}',
    '#[cfg(test)]',
    'mod tests {',
    '    fn t() { let _ = "127.0.0.1:8181"; }',
    '}',
    'fn after() {}',
    '',
  ].join('\n');
  assert.equal(testRanges(text).length, 1);
  const entries = scanText('crates/demo/src/lib.rs', text, { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].classification, 'intentional');
});

test('standalone #[test] functions are treated as test code', () => {
  const text = [
    'fn helper() {}',
    '#[test]',
    'fn checks() {',
    '    assert_eq!("127.0.0.1:3033", ORIGIN);',
    '}',
    '',
  ].join('\n');
  assert.equal(testRanges(text).length, 1);
  const entries = scanText('crates/demo/src/checks.rs', text, { versions, allowlist });
  assert.equal(entries[0].classification, 'intentional');
});

test('a direct SurrealDB connect outside the engine is a violation', () => {
  const entries = scanText(
    'crates/demo/src/lib.rs',
    'let db = surrealdb::engine::any::connect(url).await?;',
    { versions, allowlist },
  );
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'connect');
  assert.equal(entries[0].classification, 'violation');
});

test('the engine connection module owns client connects', () => {
  const entries = scanText(
    'crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs',
    'let db = surrealdb::engine::any::connect(url).await?;',
    { versions, allowlist },
  );
  assert.equal(entries[0].classification, 'authority');
});

test('a machine-specific absolute path in source is a violation', () => {
  const entries = scanText('crates/demo/src/lib.rs', 'let dir = "C:\\\\phx-t";', { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'machine-path');
  assert.equal(entries[0].classification, 'violation');
});

test('a credential-shaped literal in source is a violation', () => {
  const fakeKey = 'sk-or-v1-' + '0123456789abcdef'.repeat(2);
  const entries = scanText('crates/demo/src/lib.rs', `let key = "${fakeKey}";`, { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'secret');
  assert.equal(entries[0].classification, 'violation');
});

test('workflow and deploy files are scanned too', () => {
  const entries = scanText('.github/workflows/demo.yml', 'run: curl http://127.0.0.1:9000', { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'host');
  assert.equal(entries[0].classification, 'violation');
});

test('the version authority is classified as authority', () => {
  const entries = scanText('config/versions.json', `{ "rust": "${versions.rust}" }`, { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].classification, 'authority');
});

test('generated files are classified as generated', () => {
  const entries = scanText('config/generated/model-catalog.json', `"surrealdb": "${versions.surrealdb}"`, { versions, allowlist });
  assert.equal(entries[0].classification, 'generated');
});

test('allowlisted entries are intentional', () => {
  const entries = scanText(
    'crates/platform/security/phoenix-security/src/ssrf.rs',
    'let proxy = "127.0.0.1:3128";',
    { versions, allowlist },
  );
  assert.equal(entries[0].classification, 'intentional');
});

test('a version literal outside an authority is a violation', () => {
  const entries = scanText('Cargo.toml', `surrealdb = { version = "=${versions.surrealdb}" }`, { versions, allowlist });
  assert.equal(entries.length, 1);
  assert.equal(entries[0].kind, 'version');
  assert.equal(entries[0].value, versions.surrealdb);
  assert.equal(entries[0].classification, 'violation');
});

test('longer dotted numbers do not match a version', () => {
  const entries = scanText('crates/demo/src/lib.rs', 'let ip = "169.254.169.254";', { versions, allowlist });
  assert.equal(entries.length, 0);
});
