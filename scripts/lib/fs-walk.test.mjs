import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { walkFiles } from './fs-walk.mjs';

function temporaryRoot(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'phoenix-fs-walk-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}

test('path and directory filters preserve the recursive file set', (t) => {
  const root = temporaryRoot(t);
  const source = path.join(root, 'src');
  fs.mkdirSync(path.join(source, 'visible', 'nested'), { recursive: true });
  fs.mkdirSync(path.join(source, 'excluded'), { recursive: true });
  fs.writeFileSync(path.join(source, 'visible', 'kept.rs'), '');
  fs.writeFileSync(path.join(source, 'visible', 'nested', 'also-kept.rs'), '');
  fs.writeFileSync(path.join(source, 'excluded', 'not-walked.rs'), '');
  fs.writeFileSync(path.join(source, 'filtered.js'), '');

  const files = walkFiles(root, 'ci-gate', {
    subdir: 'src',
    maxDepth: Infinity,
    excludedDirs: [],
    extensions: ['.rs'],
    directoryFilter: (relativePath) => !relativePath.endsWith('/excluded'),
    pathFilter: (relativePath) => !relativePath.endsWith('/not-walked.rs'),
  });

  assert.deepEqual(
    files.map((file) => path.relative(root, file).split(path.sep).join('/')).sort(),
    ['src/visible/kept.rs', 'src/visible/nested/also-kept.rs'],
  );
});

test('matching symlink entries are included only when explicitly requested', (t) => {
  const root = temporaryRoot(t);
  const linkedEntry = {
    name: 'linked.rs',
    isDirectory: () => false,
    isFile: () => false,
    isSymbolicLink: () => true,
  };
  const originalReadDirectory = fs.readdirSync;
  fs.readdirSync = (directory, options) => {
    if (path.resolve(directory) === root) return [linkedEntry];
    return originalReadDirectory(directory, options);
  };

  try {
    const options = {
      maxDepth: Infinity,
      excludedDirs: [],
      extensions: ['.rs'],
      pathFilter: (relativePath) => relativePath === 'linked.rs',
    };
    assert.deepEqual(walkFiles(root, 'ci-gate', options), []);
    assert.deepEqual(walkFiles(root, 'ci-gate', { ...options, includeSymlinkEntries: true }), [
      path.join(root, 'linked.rs'),
    ]);
  } finally {
    fs.readdirSync = originalReadDirectory;
  }
});
