// Coverage pin for the shared transitive-import stubs. When W2 moved envelope
// helpers into `api-envelope.ts` and made `http.ts` import `api-client.ts`,
// loaders that rewired one dependency broke on the next one. Every relative
// import of every module whose loader uses the helper must be resolvable by the
// helper's map — real `src/lib/*.ts` source, transpiled and recursively wired —
// so adding a new runtime import fails this test in one place instead of
// dozens of unrelated suites.
import assert from "node:assert/strict";
import test from "node:test";
import {
  hasStub,
  libSource,
  relativeLibImports,
  rewriteLibImports,
  stubModuleExports,
  stubModuleUrl,
  UPDATED_MODULES,
} from "../support/transitive-import-stubs.mjs";

test("the stub map covers every lib import of every updated module", () => {
  for (const name of UPDATED_MODULES) {
    const imports = relativeLibImports(libSource(name));
    assert.ok(imports.length > 0, `${name} should have at least one lib import to pin`);
    for (const specifier of imports) {
      assert.ok(
        hasStub(specifier),
        `${name} imports ${specifier}, which transitive-import-stubs.mjs cannot resolve`,
      );
      assert.match(stubModuleUrl(specifier), /^data:text\/javascript;base64,/, specifier);
    }
  }
});

test("the map resolves real module exports, not empty namespaces", () => {
  const envelope = stubModuleExports("./api-envelope");
  assert.equal(typeof envelope.optNum, "function");
  assert.equal(typeof envelope.asRecord, "function");
  assert.equal(envelope.optNum(undefined), null);
  assert.equal(envelope.optNum(0), 0);

  const client = stubModuleExports("./api-client");
  assert.equal(typeof client.createApiClient, "function");
  assert.equal(typeof client.configuredFetchWithTimeout, "function");
});

test("rewiring leaves unknown specifiers untouched and honours overrides", () => {
  const source =
    'import { get } from "./http";\nimport { optNum } from "./api-envelope";\nimport x from "./not-a-lib";';
  const code = rewriteLibImports(source, { "./http": "data:text/javascript,stub" });
  assert.match(code, /from "data:text\/javascript,stub"/);
  assert.doesNotMatch(code, /from "\.\/http"/);
  assert.doesNotMatch(code, /from "\.\/api-envelope"/);
  assert.match(code, /from "\.\/not-a-lib"/);
});
