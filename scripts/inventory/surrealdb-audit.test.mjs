import assert from "node:assert/strict";
import test from "node:test";
import { maskRust, rustFunctions } from "./surrealdb-audit.mjs";

test("comments, nested blocks and literals preserve offsets", () => {
  const source = '/* a /* nested */ block */\npub async fn read(&self) { let raw = r###"}; //"###; let s = "escaped \\\" }"; }';
  const mask = maskRust(source);
  assert.equal(mask.length, source.length);
  assert.equal(mask.split("\n").length, source.split("\n").length);
  assert.deepEqual(rustFunctions(source).map((row) => row.operation), ["read"]);
});

test("lifetimes are not mistaken for character literals", () => {
  assert.deepEqual(rustFunctions("pub fn borrow<'a>(&'a self) -> &'a str { let c = '}'; \"ok\" }").map((row) => row.operation), ["borrow"]);
});

test("abstract methods do not consume the following body", () => {
  const rows = rustFunctions('async fn first(&self) -> Result<()>; async fn second(&self) -> Result<()> { unavailable("second") }');
  assert.equal(rows.length, 2);
  assert.equal(rows[0].body, ";");
  assert.match(rows[1].body, /unavailable\("second"\)/);
});

test("nested argument and return types remain in signatures", () => {
  const rows = rustFunctions("pub async fn query(&self, callback: impl Fn(i64) -> (i64, i64)) -> Result<Vec<(i64, i64)>> { Ok(vec![]) }");
  assert.equal(rows[0].operation, "query");
  assert.match(rows[0].signature, /Result<Vec<\(i64, i64\)>>/);
});
