import assert from "node:assert/strict";
import test from "node:test";
import { assertRustRoutes } from "../support/rust-route-contract.mjs";

function fixture({
  routes = 'Router::new().route("/api/example", get(read).post(write))',
  mount = ".merge(example::router())",
} = {}) {
  const sources = {
    "example.rs": `pub fn router() -> Router<State> { ${routes} }`,
    "lib.rs": `pub fn router_with_extras() -> Router { Router::new()${mount} }`,
  };
  return {
    files: ["example.rs"],
    mounts: [
      { file: "lib.rs", operation: "router_with_extras", contribution: "example::router()" },
    ],
    read: (file) => sources[file.pathname.split("/").at(-1)],
  };
}

test("current Rust source pins require the correct path, method, and composition", () => {
  assertRustRoutes(
    [
      ["GET", "/api/example"],
      ["POST", "/api/example"],
    ],
    fixture(),
  );
  assert.throws(() => assertRustRoutes([["DELETE", "/api/example"]], fixture()), /missing DELETE/);
  assert.throws(() => assertRustRoutes([["GET", "/api/missing"]], fixture()), /missing GET/);
});

test("macro route groups count only when their builder is merged into the router", () => {
  const mount = [
    "macro_rules! merge_route_group { ($name:literal, $route_builder:expr) => {{",
    "let routes = $route_builder; router = router.merge(routes); }}; }",
    'merge_route_group!("example", example::router());',
  ].join(" ");
  assert.doesNotThrow(() => assertRustRoutes([["GET", "/api/example"]], fixture({ mount })));

  const detached = mount.replace("router = router.merge(routes);", "let _detached = routes;");
  assert.throws(
    () => assertRustRoutes([["GET", "/api/example"]], fixture({ mount: detached })),
    /does not compose/,
  );
});

test("detached route declarations cannot earn a composed-route contract pass", () => {
  assert.throws(
    () => assertRustRoutes([["GET", "/api/example"]], fixture({ mount: "" })),
    /does not compose/,
  );
});

test("commented registrations and composition examples do not count", () => {
  const data = fixture({ routes: 'Router::new() /* .route("/api/example", get(read)) */' });
  assert.throws(() => assertRustRoutes([["GET", "/api/example"]], data), /missing GET/);
  assert.throws(
    () =>
      assertRustRoutes(
        [["GET", "/api/example"]],
        fixture({ mount: " /* .merge(example::router()) */" }),
      ),
    /does not compose/,
  );
});

test("missing active API source is a failure, not a skipped contract check", () => {
  const data = fixture();
  data.read = () => {
    throw new Error("source missing");
  };
  assert.throws(() => assertRustRoutes([["GET", "/api/example"]], data), /source missing/);
});
