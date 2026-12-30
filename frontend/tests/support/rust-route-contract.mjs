// Test-only source pins. Registration/composition is not proof of live auth, storage, or E2E behavior.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { sourceDeclarations } from "../../../scripts/inventory/production-inventory.mjs";
import { maskRust, rustFunctions } from "../../../scripts/inventory/surrealdb-audit.mjs";

const HOSTS_SOURCE = new URL("../../../crates/hosts/", import.meta.url);
const API_SOURCE = new URL("phoenix-api/src/", HOSTS_SOURCE);
const PARITY_SOURCE = new URL("phoenix-api-parity/src/", HOSTS_SOURCE);

/**
 * Route modules move between the monolithic phoenix-api crate and the sibling
 * phoenix-api-* host crates while refactors are in flight. Resolve a pin against
 * its declared path first, then against the small set of plausible current
 * homes. A module that cannot be found is a hard failure, never a skipped check.
 */
function candidateRoots(file, root) {
  const parts = file.split("/");
  const area = parts.length > 2 ? parts[1] : "";
  const roots = [];
  if (/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(area)) {
    roots.push(new URL(`phoenix-api-${area}/src/`, HOSTS_SOURCE));
  }
  roots.push(root, API_SOURCE, PARITY_SOURCE);
  // Parity routes now live in phoenix-api/src/routes/parity after the split;
  // older pins still name them as `routes/tail.rs` etc.
  roots.push(new URL("phoenix-api/src/routes/parity/", HOSTS_SOURCE));
  try {
    for (const entry of readdirSync(HOSTS_SOURCE, { withFileTypes: true })) {
      if (entry.isDirectory() && /^phoenix-api(?:-[a-z0-9]+)+$/.test(entry.name)) {
        roots.push(new URL(`${entry.name}/src/`, HOSTS_SOURCE));
      }
    }
  } catch {
    // Best effort: the explicit roots above still cover the known crates.
  }
  return [...new Map(roots.map((url) => [url.href, url])).values()];
}

/** Declared path, crate-local path without the `routes/` prefix, then flat basename. */
function candidatePaths(file) {
  const parts = file.split("/");
  const paths = [file];
  if (file.startsWith("routes/")) paths.push(file.slice("routes/".length));
  paths.push(parts.at(-1));
  return [...new Set(paths)];
}

function routerBody(file, operation, read, root = API_SOURCE) {
  assert.ok(
    !file.startsWith("/") && !file.includes(".."),
    "source pin must stay inside its crate source",
  );
  const attempts = [];
  for (const candidateRoot of candidateRoots(file, root)) {
    for (const relative of candidatePaths(file)) {
      const url = new URL(relative, candidateRoot);
      let text;
      try {
        text = read(url);
      } catch (error) {
        attempts.push(`${url.pathname}: ${error.message}`);
        continue;
      }
      if (typeof text !== "string" || !text.trim()) {
        attempts.push(`${url.pathname}: no source text`);
        continue;
      }
      const body = rustFunctions(text).find((item) => item.operation === operation)?.body;
      if (body) return body;
      attempts.push(`${url.pathname}: no ${operation}() function`);
    }
  }
  assert.fail(
    `Rust route module ${file} (${operation}) is missing from every known crate source. ` +
      `Tried: ${attempts.join("; ")}`,
  );
}

/**
 * Whether `body` composes `family`'s router with this contribution.
 *
 * The family name is a string literal, so `maskRust` blanks it and a plain
 * substring check on the masked body can never match. The raw body carries it,
 * but a comment could spell the same call, so the match is accepted only when
 * the mask proves the same offset is live code. rustfmt writes the call across
 * lines with a trailing comma; neither is semantic and both are tolerated.
 */
function mountsFamily(body, family, contribution) {
  const masked = maskRust(body);
  const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(
    `\\.mount_host_family\\(\\s*"${escapeRegExp(family)}"\\s*,\\s*${escapeRegExp(contribution)}\\s*,?\\s*\\)`,
    "g",
  );
  for (const match of body.matchAll(pattern)) {
    if (masked.startsWith(".mount_host_family(", match.index)) return true;
  }
  return false;
}

export function assertRustRoutes(
  required,
  { files, parityFiles, mounts, read = (file) => readFileSync(file, "utf8") },
) {
  assert.ok(
    (files?.length ?? 0) + (parityFiles?.length ?? 0) > 0 && mounts.length > 0,
    "route pins must check registration and composition",
  );
  const declared = [
    ...(files ?? []).flatMap((file) => sourceDeclarations(routerBody(file, "router", read)).routes),
    ...(parityFiles ?? []).flatMap(
      (file) => sourceDeclarations(routerBody(file, "router", read, PARITY_SOURCE)).routes,
    ),
  ];
  for (const [method, path] of required) {
    assert.ok(
      declared.some((item) => item.path === path && item.methods.includes(method.toLowerCase())),
      `Rust API is missing ${method.toUpperCase()} ${path}`,
    );
  }
  for (const mount of mounts) {
    const root = mount.root === "parity" ? PARITY_SOURCE : API_SOURCE;
    const rawBody = routerBody(mount.file, mount.operation ?? "router", read, root);
    const body = maskRust(rawBody).replace(/\s+/g, "");
    const directMerge = body.includes(`.merge(${mount.contribution})`);
    const familyMount = mount.family && mountsFamily(rawBody, mount.family, mount.contribution);
    const routeGroupMacroStart = body.indexOf("macro_rules!merge_route_group");
    const firstRouteGroupCall = body.indexOf("merge_route_group!(", routeGroupMacroStart);
    const routeGroupMacro =
      routeGroupMacroStart >= 0 && firstRouteGroupCall >= 0
        ? body.slice(routeGroupMacroStart, firstRouteGroupCall)
        : "";
    const macroFeedsRouter = routeGroupMacro.includes("router=router.merge(routes);");
    const escapedContribution = mount.contribution.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const macroInvocation = new RegExp(
      `merge_route_group!\\([^,]*,${escapedContribution}\\);`,
    ).test(body);
    assert.ok(
      directMerge || familyMount || (macroFeedsRouter && macroInvocation),
      `${mount.file} does not compose ${mount.contribution}`,
    );
  }
}

export const coreMount = (contribution) => ({
  file: "lib.rs",
  operation: "router_with_extras_and_frontend_dir",
  contribution,
  family: {
    "routes::core::router()": "core",
    "routes::execution::router()": "execution",
  }[contribution],
});
export const parityMount = (contribution) => ({
  file: "routes/mod.rs",
  root: "parity",
  contribution,
});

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
  // rustfmt writes this call across lines with a trailing comma; the comma is
  // formatting, not wiring, so it is tolerated rather than pinned.
  const inCrateMatch = /\.mount_host_family\("parity",routes::parity::router\(\),?\)/.exec(
    stripped,
  );
  const inCrate = inCrateMatch ? inCrateMatch.index : -1;
  const mergeAt = viaExtras !== -1 ? viaExtras : inCrate;
  const layerAt = stripped.indexOf(".layer(auth_middleware.clone())");
  assert.ok(mergeAt !== -1, "lib.rs does not compose the parity router (via extras or in-crate)");
  assert.ok(layerAt !== -1, "lib.rs lost the auth middleware layer");
  assert.ok(mergeAt < layerAt, "the parity router must compose BEFORE the auth middleware layer");
}

export function assertHostFamilyWired(
  { file = "lib.rs", operation = "router_with_extras_and_frontend_dir", family, contribution },
  read = (path) => readFileSync(path, "utf8"),
) {
  const raw = routerBody(file, operation, read);
  // The family name is a string literal, blanked by the mask, so the call is
  // located in the raw source and accepted only where the mask proves the same
  // offset is live code. rustfmt's trailing comma is tolerated.
  const masked = maskRust(raw);
  const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const mount = new RegExp(
    `\\.mount_host_family\\(\\s*"${escapeRegExp(family)}"\\s*,\\s*${escapeRegExp(contribution)}\\s*,?\\s*\\)`,
  ).exec(raw);
  assert.ok(
    mount && masked.startsWith(".mount_host_family(", mount.index),
    `${file} does not mount ${family} family router ${contribution}`,
  );
  if (family === "evolution") {
    const authAt = masked.indexOf(".layer(auth_middleware.clone())", mount.index);
    assert.notEqual(authAt, -1, "evolution routes must be wrapped by auth middleware");
  }
}
