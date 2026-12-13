import { test } from 'node:test';
import assert from 'node:assert/strict';

import { findEnvVars, undocumented } from './check-env-vars.mjs';

test('finds literal and constant-named environment reads', () => {
  const source = [
    'const X: &str = "PHOENIX_FOO";',
    'let a = std::env::var("PHOENIX_BAR");',
    'let b = std::env::var(X);',
    'let c = non_empty_var("PHOENIX_BAZ");',
    'let d = std::env::var("PATH");',
  ].join('\n');
  assert.deepEqual([...findEnvVars(source)].sort(), ['PHOENIX_BAR', 'PHOENIX_BAZ', 'PHOENIX_FOO']);
});

test('reports only the variables missing from the documentation corpus', () => {
  const documented = 'Set PHOENIX_FOO or PHOENIX_BAR=... in the environment.';
  assert.deepEqual(undocumented(['PHOENIX_FOO', 'PHOENIX_BAR', 'PHOENIX_BAZ'], documented), ['PHOENIX_BAZ']);
});
