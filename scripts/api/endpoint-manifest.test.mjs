import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { generateManifest, manifestDifferences, renderManifest } from "./endpoint-manifest.mjs";

const COMMIT = "test-commit";
const GENERATED_UTC = "2026-01-01T00:00:00.000Z";

function fixture(files) {
  const root = mkdtempSync(join(tmpdir(), "endpoint-manifest-"));
  for (const [name, content] of Object.entries(files)) {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
  }
  return root;
}

function generate(root) {
  return generateManifest({ root, commit: COMMIT, generatedUtc: GENERATED_UTC });
}

function endpointKeys(manifest) {
  return manifest.endpoints.map((endpoint) => `${endpoint.method} ${endpoint.path}`);
}

const LIB = "crates/hosts/phoenix-api/src/lib.rs";

test("extracts simple literal routes and method routers", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::{get, post}, Router};
pub fn router() -> Router {
    Router::new()
        .route("/api/things", get(list).post(create))
        .route("/api/things/{id}", axum::routing::delete(remove))
}
`,
  });
  try {
    const manifest = generate(root);
    assert.deepEqual(endpointKeys(manifest), [
      "GET /api/things",
      "POST /api/things",
      "DELETE /api/things/{id}",
    ]);
    assert.equal(manifest.counts.total, 3);
    assert.equal(manifest.counts.distinct_method_paths, 3);
    assert.equal(manifest.counts.duplicates.length, 0);
    assert.ok(manifest.endpoints.every((endpoint) => endpoint.source_file === LIB));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("resolves inline and function-call nest prefixes", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::get, Router};
mod sub;
pub fn router() -> Router {
    Router::new()
        .nest("/api", Router::new().route("/inner", get(inner)))
        .nest("/v1", sub::router())
}
`,
    "crates/hosts/phoenix-api/src/sub.rs": `use axum::{routing::post, Router};
pub fn router() -> Router {
    Router::new().route("/deep", post(deep))
}
`,
  });
  try {
    const manifest = generate(root);
    assert.deepEqual(endpointKeys(manifest), ["GET /api/inner", "POST /v1/deep"]);
    assert.equal(manifest.unresolved.length, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("uses plugin route registrations as namespace mounts", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::get, Router};
fn activate(context: &PluginContext) {
    context.register_required_route(
        "/api/plugins/demo/v1",
        Router::new().route("/items", get(list))
    );
}
`,
  });
  try {
    const manifest = generate(root);
    assert.deepEqual(endpointKeys(manifest), ["GET /api/plugins/demo/v1/items"]);
    assert.equal(manifest.unresolved.length, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("keeps every method when several are registered on one path", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::{delete, get, post}, Router};
pub fn router() -> Router {
    Router::new().route("/multi", get(read).post(write).delete(remove))
}
`,
  });
  try {
    const manifest = generate(root);
    assert.deepEqual(endpointKeys(manifest), ["DELETE /multi", "GET /multi", "POST /multi"]);
    assert.equal(manifest.counts.distinct_method_paths, 3);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("reports duplicate method+path registrations with both sites", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::get, Router};
fn first() -> Router { Router::new().route("/dup", get(handler)) }
fn second() -> Router { Router::new().route("/dup", get(handler)) }
`,
  });
  try {
    const manifest = generate(root);
    assert.equal(manifest.counts.duplicates.length, 1);
    assert.equal(manifest.counts.duplicates[0].method, "GET");
    assert.equal(manifest.counts.duplicates[0].path, "/dup");
    assert.deepEqual(manifest.counts.duplicates[0].sites, [`${LIB}:2`, `${LIB}:3`]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("lists dynamic routes and dynamic nest prefixes as unresolved, never invents paths", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::get, Router};
pub fn router(path: &str) -> Router {
    Router::new()
        .route(path, get(dynamic))
        .nest(prefix(), Router::new().route("/inside", get(inside)))
}
`,
  });
  try {
    const manifest = generate(root);
    assert.deepEqual(manifest.endpoints, []);
    const reasons = manifest.unresolved.map((item) => `${item.source_file}:${item.source_line} ${item.reason}`);
    assert.ok(reasons.includes(`${LIB}:4 dynamic route path`));
    assert.ok(reasons.includes(`${LIB}:5 dynamic nest prefix`));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("is deterministic: same source produces the same bytes", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::{get, post}, Router};
pub fn router() -> Router {
    Router::new()
        .route("/b", post(b))
        .route("/a", get(a))
}
`,
  });
  try {
    const first = renderManifest(generate(root));
    const second = renderManifest(generate(root));
    assert.equal(first, second);
    const manifest = JSON.parse(first);
    assert.deepEqual(manifest.endpoints.map((endpoint) => endpoint.path), ["/a", "/b"]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("check comparison ignores generated_from but detects source drift", () => {
  const root = fixture({
    [LIB]: `use axum::{routing::get, Router};
pub fn router() -> Router { Router::new().route("/one", get(one)) }
`,
  });
  try {
    const manifest = generate(root);
    const restamped = { ...manifest, generated_from: { commit: "other", generated_utc: "2026-02-02T00:00:00.000Z" } };
    assert.deepEqual(manifestDifferences(manifest, restamped), []);
    const stale = { ...restamped, endpoints: [], counts: { total: 0, distinct_method_paths: 0, duplicates: [] } };
    assert.deepEqual(manifestDifferences(manifest, stale), ["endpoints", "counts"]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
