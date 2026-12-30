// settings-identity-copy.test.mjs - the name field describes where the name is.
//
// The field said "Stored only in this browser", but `writeOperatorName`
// persists to SurrealDB through `/api/preferences/operator.identity` and the
// value is read back by every client of this installation. The copy is the
// contract here: a storage claim the code does not keep is a lie about the
// operator's own data.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const settings = read("../../src/components/sections/SettingsSection.tsx");
const operator = read("../../src/lib/operator.ts");

test("the persisted operator name is not described as browser-only", () => {
  // The code really persists it to the server...
  assert.match(operator, /writeServerPreference\(OPERATOR_PREF_NS/);
  // ...so the copy must not claim otherwise.
  assert.doesNotMatch(settings, /Stored only in this browser/);
  assert.doesNotMatch(settings, /Your local identity in this browser/);
});

test("the name field says it belongs to this Phoenix installation", () => {
  assert.match(settings, /stored on this Phoenix installation/i);
});

test("the workspace profile describes the runtime Phoenix actually is", () => {
  // The card claimed "LangGraph + FastAPI Super-Agent" - a stack this
  // repository does not run. The host is Rust, the store is SurrealDB and the
  // frontend is React.
  assert.doesNotMatch(settings, /LangGraph \+ FastAPI/);
  assert.doesNotMatch(settings, /Super-Agent/);
  assert.match(settings, /Rust agent host \+ React frontend/);
  assert.match(settings, /SurrealDB is the durable store/);
});

test("one failed settings read cannot blank the seven that answered", () => {
  // A single Promise.all rejected the whole load when the model catalog
  // failed: the header painted "Offline" and every subsystem "unavailable".
  assert.match(
    settings,
    /const \[mList, pCat, pResult, v, f, ih, id, updateState\] = await Promise\.allSettled\(\[/,
  );
  assert.doesNotMatch(settings, /await Promise\.all\(\[\s*fetchAvailableModels\(\)/);
  // Each panel keeps its own state from its own settled result.
  assert.match(settings, /if \(mList\.status === "fulfilled"\)/);
  assert.match(settings, /if \(pCat\.status === "fulfilled"\)/);
  assert.match(settings, /if \(pResult\.status === "fulfilled"\)/);
  assert.match(settings, /setProbesUnavailable\(true\)/);
  assert.match(settings, /setProvidersCatalogUnavailable\(true\)/);
  // A failed model read is disclosed beside the grid, never swallowed, and its
  // count is dropped rather than printed as a confident zero.
  assert.match(settings, /modelsUnavailable && \(/);
  assert.match(
    settings,
    /The model catalog could not be read from the Gateway, so the models it offers are unknown rather than none\./,
  );
  assert.match(settings, /!modelsLoading && !modelsUnavailable && models\.length === 0/);
});
