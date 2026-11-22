// Test-only source pins. Registration/composition is not proof of live auth, storage, or E2E behavior.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { maskRust, rustFunctions } from "../../../scripts/surrealdb-audit.mjs";
import { sourceDeclarations } from "../../../scripts/production-inventory.mjs";

const API_SOURCE = new URL("../../../crates/hosts/phoenix-api/src/", import.meta.url);
const PARITY_SOURCE = new URL("../../../crates/hosts/phoenix-api-parity/src/", import.meta.url);

function routerBody(file, operation, read, root = API_SOURCE) {
  assert.ok(!file.startsWith("/") && !file.includes(".."), "source pin must stay inside its crate source");
  const text = read(new URL(file, root));
  const body = rustFunctions(text).find((item) => item.operation === operation)?.body;
  assert.ok(body, `${file} does not define ${operation}`);
  return body;
}

export function assertRustRoutes(required, { files, parityFiles, mounts, read = (file) => readFileSync(file, "utf8") }) {
  assert.ok((files?.length ?? 0) + (parityFiles?.length ?? 0) > 0 && mounts.length > 0,
    "route pins must check registration and composition");
  const declared = [
    ...(files ?? []).flatMap((file) => sourceDeclarations(routerBody(file, "router", read)).routes),
    ...(parityFiles ?? []).flatMap((file) => sourceDeclarations(routerBody(file, "router", read, PARITY_SOURCE)).routes),
  ];
  for (const [method, path] of required) {
    assert.ok(declared.some((item) => item.path === path && item.methods.includes(method.toLowerCase())),
      `Rust API is missing ${method.toUpperCase()} ${path}`);
  }
  for (const mount of mounts) {
    const root = mount.root === "parity" ? PARITY_SOURCE : API_SOURCE;
    const body = maskRust(routerBody(mount.file, mount.operation ?? "router", read, root)).replace(/\s+/g, "");
    assert.ok(body.includes(`.merge(${mount.contribution})`),
      `${mount.file} does not compose ${mount.contribution}`);
  }
}

export const coreMount = (contribution) => ({ file: "lib.rs", operation: "router_with_extras", contribution });
export const parityMount = (contribution) => ({ file: "routes/mod.rs", root: "parity", contribution });

/**
 * The parity surface composes INSIDE the layer stack, before the auth
 * middleware. Axum layers only wrap routes added before them, so a merge after
 * `router_with_extras` returned would leave every parity route
 * unauthenticated. This pin exists because that bug shipped once.
 *
 * Two wirings are valid: the extracted phoenix-api-parity crate hands its
 * router over through `extras.parity_routes`, or — while that crate does not
 * compile — the in-crate `routes::parity::router()` is merged directly. Both
 * must happen in lib.rs before `.layer(auth_middleware.clone())`.
 */
export function assertParityWired(read = (file) => readFileSync(file, "utf8")) {
  const lib = read(new URL("../../../crates/hosts/phoenix-api/src/lib.rs", import.meta.url));
  const stripped = lib.replace(/\s+/g, "");
  const viaExtras = stripped.indexOf(".merge(extras.parity_routes.take()");
  const inCrate = stripped.indexOf(".merge(routes::parity::router())");
  const mergeAt = viaExtras !== -1 ? viaExtras : inCrate;
  const layerAt = stripped.indexOf(".layer(auth_middleware.clone())");
  assert.ok(mergeAt !== -1, "lib.rs does not compose the parity router (via extras or in-crate)");
  assert.ok(layerAt !== -1, "lib.rs lost the auth middleware layer");
  assert.ok(mergeAt < layerAt, "the parity router must compose BEFORE the auth middleware layer");
}
