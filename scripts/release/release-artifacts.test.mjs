import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";

const releaseYml = fs.readFileSync(new URL("../../.github/workflows/release.yml", import.meta.url), "utf8");

test("release workflow generates SBOMs for release artifacts", () => {
  assert.match(releaseYml, /name:\s*Generate SBOM/i);
  assert.match(releaseYml, /anchore\/sbom-action@dfcb83b97731532d72be422cbc51ee64adb6fd56/);
  assert.match(releaseYml, /output-file:\s*phoenix-\$\{\{\s*matrix\.target\s*\}\}\.sbom\.spdx\.json/);
  assert.match(releaseYml, /dist-sbom\/phoenix-windows-installers\.sbom\.spdx\.json/);
});

test("release workflow attests build provenance for release artifacts", () => {
  assert.match(releaseYml, /name:\s*Attest build provenance/i);
  assert.match(releaseYml, /actions\/attest-build-provenance@4d101475d8b20a2381f78447822ac1eab6504dd8/);
  assert.match(releaseYml, /subject-path:/);
});

test("release workflow keeps required permissions for provenance", () => {
  assert.match(releaseYml, /contents:\s*write/);
  assert.match(releaseYml, /id-token:\s*write/);
  assert.match(releaseYml, /attestations:\s*write/);
});

test("release workflow does not allow continue-on-error", () => {
  assert.doesNotMatch(releaseYml, /continue-on-error\s*:\s*true/i);
});