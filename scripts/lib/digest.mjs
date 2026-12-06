/**
 * Shared SHA-256 helpers for verification scripts.
 *
 * `fileDigest` deliberately keeps the TOCTOU guard from
 * `scripts/inventory/production-inventory.mjs:127-150`: the descriptor's size/mtime and
 * the path's inode/mtime must both be unchanged after the read, otherwise the
 * fingerprint is rejected instead of silently certifying a moving file.
 */
import { createHash } from "node:crypto";
import { closeSync, fstatSync, openSync, readSync, statSync } from "node:fs";

/** Hash exact bytes (used for in-memory artifacts and already-read buffers). */
export function sha256Hex(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

/** Hash a file's exact bytes, rejecting any change detected during the read. */
export function fileDigest(path) {
  const file = openSync(path, "r");
  try {
    const before = fstatSync(file);
    const hash = createHash("sha256");
    const buffer = Buffer.alloc(64 * 1024);
    let bytes = 0;
    for (;;) {
      const count = readSync(file, buffer, 0, buffer.length, null);
      if (count === 0) break;
      hash.update(buffer.subarray(0, count));
      bytes += count;
    }
    const after = fstatSync(file);
    const current = statSync(path);
    if (bytes !== before.size || after.size !== before.size || before.mtimeMs !== after.mtimeMs
        || current.ino !== before.ino || current.mtimeMs !== before.mtimeMs) {
      throw new Error("A verification input changed while it was being fingerprinted");
    }
    return hash.digest("hex");
  } finally {
    closeSync(file);
  }
}
