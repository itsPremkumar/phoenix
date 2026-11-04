/** Read-only discovery of the dedicated runtime binary, including shared Cargo caches. */
import { existsSync, lstatSync } from "node:fs";
import { join, resolve } from "node:path";

export function verificationBinaryPath(root, targetDirectory, platform = process.platform) {
  if (targetDirectory !== undefined && (typeof targetDirectory !== "string" || !targetDirectory.trim()
      || /[\0\r\n]/.test(targetDirectory))) {
    throw new Error("CARGO_TARGET_DIR must identify a valid Cargo build directory");
  }
  const target = targetDirectory === undefined ? join(root, "target") : resolve(root, targetDirectory);
  return join(target, "debug", platform === "win32" ? "phoenix-verification.exe" : "phoenix-verification");
}

export function requireVerificationBinary(root, targetDirectory) {
  const binary = verificationBinaryPath(root, targetDirectory);
  if (!existsSync(binary)) {
    throw new Error("Build the opt-in fixture binary in the selected Cargo target: cargo build -p phoenix-cli --bin phoenix-verification --features verification-runtime --locked -j 1");
  }
  const stat = lstatSync(binary);
  if (!stat.isFile() || stat.isSymbolicLink()) throw new Error("The dedicated verification binary must be a regular file, not a symlink");
  return binary;
}
