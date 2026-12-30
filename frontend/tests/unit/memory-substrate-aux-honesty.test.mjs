// A failed substrate auxiliary read must be disclosed, never rendered as an
// empty registry / blackboard / due list. The loader used to attach
// `.catch(() => [])` to three of its four reads and swallow the fourth, while
// the cards reported "No live entries", "0 models" and "0 due". Those are
// opposite claims to "the route did not answer".
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const src = readFileSync(
  new URL("../../src/components/sections/MemorySection.tsx", import.meta.url),
  "utf8",
);

test("the auxiliary loader does not collapse failed reads into fake empty data", () => {
  const body = src.slice(
    src.indexOf("const loadSubstrateAuxiliary"),
    src.indexOf("const loadWatermark"),
  );
  assert.ok(body.length > 0, "loader must be present");
  assert.doesNotMatch(body, /\.catch\(\(\) => \[\]\)/, "no empty-array fallback");
  assert.doesNotMatch(body, /\.catch\(\(\) => null\)/, "no null fallback");
  assert.doesNotMatch(body, /catch\s*\{\s*\/\/ Handled per-card/, "no swallowed error");
  assert.match(body, /setAuxErrors\(\(prev\) => \(\{ \.\.\.prev, \[key\]: errMsg\(e\) \}\)\)/);
});

test("blackboard and due cards disclose their read failure before claiming an empty result", () => {
  const card = (marker, emptyText) => {
    const at = src.indexOf(marker);
    assert.ok(at >= 0, `card ${marker} must exist`);
    const region = src.slice(at, at + 3000);
    const errorAt = region.indexOf("auxErrors.");
    const emptyAt = region.indexOf(emptyText);
    assert.ok(errorAt >= 0, `${marker} must render an error state`);
    assert.ok(emptyAt >= 0, `${marker} must still render a real empty state`);
    assert.ok(errorAt < emptyAt, `${marker}: a failed read must not be reported as empty`);
  };
  card("Swarm blackboard (", "No live entries in section");
  card("Dedicated due intentions", "No due prospective intentions");
});

test("the parametric badge says 'not reported' when its read failed", () => {
  const at = src.indexOf("Parametric model registry");
  const region = src.slice(at, at + 900);
  assert.match(region, /auxErrors\.parametric\s*\?\s*"not reported"/);
  assert.match(region, /Parametric registry could not be read — not confirmed empty/);
});

test("the due-intentions refresh blames its own card, not the substrate card", () => {
  const body = src.slice(
    src.indexOf("const loadDueIntentionsList"),
    src.indexOf("const onPromoteSensory"),
  );
  assert.match(body, /setAuxErrors\(\(prev\) => \(\{ \.\.\.prev, due: errMsg\(e\) \}\)\)/);
  assert.doesNotMatch(body, /setSubstrateError/);
});
