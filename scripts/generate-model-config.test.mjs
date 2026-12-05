import assert from "node:assert/strict";
import test from "node:test";

import { PATHS, computeArtifacts, sha256Hex } from "./generate-model-config.mjs";

// computeArtifacts reads the real authority and never writes, so the whole
// suite can share one pair of computations.
const first = computeArtifacts(undefined, { reportWarnings: false });
const second = computeArtifacts(undefined, { reportWarnings: false });
const pricing = JSON.parse(first.files.get(PATHS.pricing));

test("regenerating produces byte-identical artifacts", () => {
  assert.deepEqual([...first.files], [...second.files]);
});

test("every generated price survives serialization unchanged", () => {
  for (const model of first.documents.models.models) {
    assert.deepEqual(
      pricing[model.canonical_id],
      model.cost_per_million,
      `price round-trip changed for ${model.canonical_id}`,
    );
  }
});

test("the manifest hashes match the emitted bytes", () => {
  for (const [relative, text] of first.files) {
    if (relative === PATHS.manifest) continue;
    assert.equal(
      first.manifest.outputs[relative].sha256,
      sha256Hex(text),
      `manifest hash mismatch for ${relative}`,
    );
  }
});

test("every authority model appears exactly once in the generated pricing", () => {
  assert.equal(Object.keys(pricing).length, first.modelIds.length);
  for (const id of first.modelIds) {
    assert.ok(Object.hasOwn(pricing, id), `missing generated price for ${id}`);
  }
});
