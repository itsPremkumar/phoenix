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

const read = (relative) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");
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
