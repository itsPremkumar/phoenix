import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// The request-id header name is a cross-language contract: the server constant
// in phoenix-api and the frontend constant must agree.

const here = path.dirname(fileURLToPath(import.meta.url));
const frontend = path.resolve(here, '..', '..');
const repo = path.resolve(frontend, '..');

export function rustRequestIdHeader(source) {
  return /const REQUEST_ID_HEADER: &str = "([^"]+)";/.exec(source)?.[1];
}

export function tsRequestIdHeader(source) {
  return /export const REQUEST_ID_HEADER = "([^"]+)";/.exec(source)?.[1];
}

test('the detector sees a mismatch (negative control)', () => {
  assert.notEqual(
    rustRequestIdHeader('const REQUEST_ID_HEADER: &str = "x-request-id";'),
    tsRequestIdHeader('export const REQUEST_ID_HEADER = "request-id";'),
  );
});

test('the frontend and server agree on the request-id header', () => {
  const rust = rustRequestIdHeader(
    fs.readFileSync(path.join(repo, 'crates', 'hosts', 'phoenix-api', 'src', 'lib.rs'), 'utf8'),
  );
  const ts = tsRequestIdHeader(
    fs.readFileSync(path.join(frontend, 'src', 'lib', 'phoenix', 'http-headers.ts'), 'utf8'),
  );
  assert.ok(rust, 'server REQUEST_ID_HEADER constant not found');
  assert.ok(ts, 'frontend REQUEST_ID_HEADER constant not found');
  assert.equal(ts, rust);
});
