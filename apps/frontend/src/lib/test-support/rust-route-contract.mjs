// Test-only source pins. Registration/composition is not proof of live auth, storage, or E2E behavior.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { maskRust, rustFunctions } from "../../../../../scripts/surrealdb-audit.mjs";
import { sourceDeclarations } from "../../../../../scripts/production-inventory.mjs";

const API_SOURCE = new URL("../../../../../crates/hosts/phoenix-api/src/", import.meta.url);

function routerBody(file, operation, read) {
  assert.ok(!file.startsWith("/") && !file.includes(".."), "source pin must stay inside the Rust API source");
  const text = read(new URL(file, API_SOURCE));
  const body = rustFunctions(text).find((item) => item.operation === operation)?.body;
  assert.ok(body, `${file} does not define ${operation}`);
  return body;
}

export function assertRustRoutes(required, { files, mounts, read = (file) => readFileSync(file, "utf8") }) {
  assert.ok(files.length > 0 && mounts.length > 0, "route pins must check registration and composition");
  const declared = files.flatMap((file) => sourceDeclarations(routerBody(file, "router", read)).routes);
  for (const [method, path] of required) {
    assert.ok(declared.some((item) => item.path === path && item.methods.includes(method.toLowerCase())),
      `Rust API is missing ${method.toUpperCase()} ${path}`);
  }
  for (const mount of mounts) {
    const body = maskRust(routerBody(mount.file, mount.operation ?? "router", read)).replace(/\s+/g, "");
    assert.ok(body.includes(`.merge(${mount.contribution})`),
      `${mount.file} does not compose ${mount.contribution}`);
  }
}

export const coreMount = (contribution) => ({ file: "lib.rs", operation: "router_with_extras", contribution });
export const parityMount = (contribution) => ({ file: "routes/parity/mod.rs", contribution });
