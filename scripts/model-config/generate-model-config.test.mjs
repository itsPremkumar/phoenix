import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { PATHS, SCRIPT_ROOT, computeArtifacts, sha256Hex } from "./generate-model-config.mjs";
import { project } from "./model-config-projection.mjs";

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

test("generated artifacts are identical for LF and CRLF authority files", (t) => {
  const roots = ["\n", "\r\n"].map((lineEnding) => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), "phoenix-model-config-eol-"));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    for (const relative of [PATHS.models, PATHS.providers]) {
      const source = fs.readFileSync(path.join(SCRIPT_ROOT, relative), "utf8");
      const normalized = source.replace(/\r\n?/g, "\n");
      const destination = path.join(root, relative);
      fs.mkdirSync(path.dirname(destination), { recursive: true });
      fs.writeFileSync(destination, normalized.replace(/\n/g, lineEnding), "utf8");
    }
    return root;
  });

  const [lfArtifacts, crlfArtifacts] = roots.map((root) => computeArtifacts(root, { reportWarnings: false }));
  assert.deepEqual([...crlfArtifacts.files], [...lfArtifacts.files]);
  assert.deepEqual(crlfArtifacts.manifest.sources, lfArtifacts.manifest.sources);
});

test("the config projection verifies canonical source hashes", async () => {
  const projection = await project(SCRIPT_ROOT, { light: false });
  assert.deepEqual(projection.manifest_drift, []);
  for (const relative of [PATHS.models, PATHS.providers]) {
    assert.equal(projection.sources[relative].bytes, first.manifest.sources[relative].bytes);
    assert.equal(projection.sources[relative].sha256, first.manifest.sources[relative].sha256);
  }
});

test("every authority model appears exactly once in the generated pricing", () => {
  assert.equal(Object.keys(pricing).length, first.modelIds.length);
  for (const id of first.modelIds) {
    assert.ok(Object.hasOwn(pricing, id), `missing generated price for ${id}`);
  }
});
