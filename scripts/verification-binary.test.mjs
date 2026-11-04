import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import test from "node:test";
import { requireVerificationBinary, verificationBinaryPath } from "./verification-binary.mjs";

function directory(t) {
  const parent = process.env.LOCALAPPDATA ? join(process.env.LOCALAPPDATA, "Temp/opencode") : join(tmpdir(), "opencode");
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-shared-target-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

test("worktree discovery honors a shared target without changing the dedicated binary name", (t) => {
  const root = directory(t);
  const checkout = join(root, "worktree");
  const target = join(root, "shared-target");
  assert.equal(verificationBinaryPath(checkout, target, "win32"), join(target, "debug/phoenix-verification.exe"));
  assert.equal(verificationBinaryPath(checkout, target, "linux"), join(target, "debug/phoenix-verification"));
  assert.equal(verificationBinaryPath(checkout, undefined, "win32"), join(checkout, "target/debug/phoenix-verification.exe"));
});

test("an operator binary is never adopted as fallback and inspection never creates output", (t) => {
  const root = directory(t);
  const target = join(root, "shared-target");
  mkdirSync(join(target, "debug"), { recursive: true });
  writeFileSync(join(target, "debug", process.platform === "win32" ? "phoenix.exe" : "phoenix"), "operator artifact");
  assert.throws(() => requireVerificationBinary(join(root, "worktree"), target), /Build the opt-in/);
  assert.equal(existsSync(join(root, "worktree")), false);
  const dedicated = verificationBinaryPath(root, target);
  writeFileSync(dedicated, "isolated verification artifact");
  assert.equal(requireVerificationBinary(root, target), dedicated);
});

test("invalid target selections fail rather than choosing a different runtime", (t) => {
  const root = directory(t);
  for (const target of ["", " ", "unsafe\0path", "unsafe\npath", 42]) {
    assert.throws(() => verificationBinaryPath(root, target), /CARGO_TARGET_DIR/);
  }
});
