import { test } from 'node:test';
import assert from 'node:assert/strict';

import { regressions, tableConstants, tableReferences } from './check-table-literals.mjs';

test('reads table constants and ignores non-table constants', () => {
  const source = [
    'pub const MEMORY_TABLE: &str = "memory_item";',
    'pub const META_TABLE: &str = "meta";',
    'pub const EMBEDDING_DIMENSION: usize = 384;',
  ].join('\n');
  assert.deepEqual([...tableConstants(source)], [
    ['MEMORY_TABLE', 'memory_item'],
    ['META_TABLE', 'meta'],
  ]);
});

test('finds table names embedded in SQL strings and as plain literals', () => {
  const source = [
    'let q = "SELECT * FROM memory_item WHERE id = $id";',
    'let t = "memory_item";',
    'let unrelated = "memory_item_archive";',
  ].join('\n');
  assert.equal(tableReferences(source, new Map([['MEMORY_TABLE', 'memory_item']])).total, 2);
});

test('a line continuation does not turn following code into a literal', () => {
  // Rust multi-line strings end lines with `\`. The string regex must treat
  // that as part of the literal; otherwise it pairs a closing quote with a
  // later opening quote and counts identifiers in between as table references.
  const source = [
    'let a = "first half \\',
    '  second half";',
    'let session = 1;',
    'let b = "third";',
  ].join('\n');
  assert.equal(tableReferences(source, new Map([['SESSION_TABLE', 'session']])).total, 0);
});

test('reports per-file regressions against a baseline', () => {
  const current = { 'a.rs': 2, 'b.rs': 1 };
  const baseline = { 'a.rs': 2 };
  assert.deepEqual(regressions(current, baseline), ['b.rs: 1 > 0']);
  assert.deepEqual(regressions({ 'a.rs': 1 }, baseline), []);
});
