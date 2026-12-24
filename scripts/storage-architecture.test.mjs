import assert from "node:assert/strict";
import test from "node:test";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { maskRust } from "./inventory/surrealdb-audit.mjs";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
function sources(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    return entry.isDirectory() ? sources(path) : entry.isFile() && entry.name.endsWith(".rs") ? [path] : [];
  });
}

test("the storage package has no reverse dependency on application services", () => {
  const manifest = readFileSync(join(root, "crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml"), "utf8");
  const dependencies = [...manifest.matchAll(/^(phoenix-[\w-]+)(?:\.|\s*=)/gm)].map((match) => match[1]);
  const allowed = (dependency) =>
    ["phoenix-core", "phoenix-plugin-sdk", "phoenix-plugins", "phoenix-security", "phoenix-surreal-engine"].includes(dependency) ||
    dependency.startsWith("phoenix-storage-");
  assert.deepEqual(dependencies.filter((dependency) => !allowed(dependency)), []);
});

test("the workspace no longer declares a second storage package", () => {
  const manifest = readFileSync(join(root, "Cargo.toml"), "utf8");
  assert.doesNotMatch(manifest, /^\s*"crates\/phoenix-storage",/m);
  assert.doesNotMatch(manifest, /^phoenix-storage\s*=/m);
  assert.equal(existsSync(join(root, "crates/phoenix-storage/Cargo.toml")), false);
});

test("native storage does not link an alternate database driver", () => {
  const manifest = readFileSync(join(root, "crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml"), "utf8");
  assert.doesNotMatch(manifest, /^(rusqlite|sqlx|libsql|turso|diesel)(?:\.|\s*=)/m);
});

test("Rust consumers do not import the deleted storage crate", () => {
  const offenders = sources(join(root, "crates")).filter((path) => /\bphoenix_storage\b/.test(maskRust(readFileSync(path, "utf8"))));
  assert.deepEqual(offenders, []);
});

test("pending memory proposals have one canonical storage-owned payload type", () => {
  const definitions = sources(join(root, "crates")).filter((path) => /\bpub struct PendingMemoryProposal\b/.test(maskRust(readFileSync(path, "utf8"))));
  assert.equal(definitions.length, 1);
  assert.match(definitions[0].replaceAll("\\", "/"), /phoenix-storage-records\/src\/records\/pending_memory_proposal\.rs$/);
});
