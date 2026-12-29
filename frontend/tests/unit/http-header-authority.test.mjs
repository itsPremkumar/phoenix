import { test } from "node:test";
import assert from "node:assert/strict";
import { createFrontendRepositoryContext } from "../support/repository-paths.mjs";

// The request-id header name is a cross-language contract: the server constant
// in phoenix-api and the frontend constant must agree.

const { readFrontend, readRepository } = createFrontendRepositoryContext(import.meta.url);

function rustRequestIdHeader(source) {
  return /const REQUEST_ID_HEADER: &str = "([^"]+)";/.exec(source)?.[1];
}

function tsRequestIdHeader(source) {
  return /export const REQUEST_ID_HEADER = "([^"]+)";/.exec(source)?.[1];
}

test("the detector sees a mismatch (negative control)", () => {
  assert.notEqual(
    rustRequestIdHeader('const REQUEST_ID_HEADER: &str = "x-request-id";'),
    tsRequestIdHeader('export const REQUEST_ID_HEADER = "request-id";'),
  );
});

test("the frontend and server agree on the request-id header", () => {
  const rust = rustRequestIdHeader(readRepository("crates/hosts/phoenix-api/src/lib.rs"));
  const ts = tsRequestIdHeader(readFrontend("src/lib/phoenix/http-headers.ts"));
  assert.ok(rust, "server REQUEST_ID_HEADER constant not found");
  assert.ok(ts, "frontend REQUEST_ID_HEADER constant not found");
  assert.equal(ts, rust);
});
