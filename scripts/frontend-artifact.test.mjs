import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import test from "node:test";
import { recordFrontendArtifact, verificationFrontendArtifact, verificationFrontendDirectory } from "./frontend-artifact.mjs";

function fixture(t) {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp/opencode") : join(tmpdir(), "opencode");
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-artifact-ownership-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dist = ".verification/verify-fixture";
  const directory = verificationFrontendDirectory(root, dist);
  mkdirSync(join(directory, "assets"), { recursive: true });
  writeFileSync(join(directory, "index.html"), '<script src="/assets/app.js"></script>');
  writeFileSync(join(directory, "assets/app.js"), "console.log('fixture');");
  return { root, dist, directory };
}

test("an incomplete build cannot be certified with a metadata file alone", (t) => {
  const { root, dist, directory } = fixture(t);
  rmSync(join(directory, "assets/app.js"));
  assert.throws(() => recordFrontendArtifact(root, dist, "a".repeat(64)), /Build/);
});

test("file additions, deletions, and content edits invalidate the artifact receipt", (t) => {
  const { root, dist, directory } = fixture(t);
  recordFrontendArtifact(root, dist, "a".repeat(64));
  writeFileSync(join(directory, "unverified.txt"), "extra");
  assert.throws(() => verificationFrontendArtifact(root, dist), /bytes do not match/);
  rmSync(join(directory, "unverified.txt"));
  assert.equal(verificationFrontendArtifact(root, dist).builder, "vite");
  const receipt = JSON.parse(readFileSync(join(directory, "artifact.json"), "utf8"));
  receipt.builder = "another-builder";
  writeFileSync(join(directory, "artifact.json"), JSON.stringify(receipt));
  assert.throws(() => verificationFrontendArtifact(root, dist), /bytes do not match/);
});

test("a verification artifact cannot redirect inspection through a junction or symlink", (t) => {
  const { root, dist, directory } = fixture(t);
  const external = join(root, "other-data");
  mkdirSync(external);
  symlinkSync(external, join(directory, "redirected"), process.platform === "win32" ? "junction" : "dir");
  assert.throws(() => recordFrontendArtifact(root, dist, "a".repeat(64)), /symbolic links or junctions/);
});
