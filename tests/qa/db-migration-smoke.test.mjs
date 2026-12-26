import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import {
  buildSurrealSqlHeaders,
  DEFAULT_NS,
  isDestructiveStatement,
  loadAllowlist,
  parseArgs,
  randomIdent,
  scanMigrationDir,
  scanSqlText,
  toHttpEndpoint,
} from "../../scripts/qa/db-migration-smoke.mjs";

const ENDPOINTS = JSON.parse(
  fs.readFileSync(new URL("../../config/endpoints.json", import.meta.url), "utf8"),
);
const DEFAULT_WS_ENDPOINT = `ws://${ENDPOINTS.host}:${ENDPOINTS.surreal}`;
const DEFAULT_HTTP_ENDPOINT = `http://${ENDPOINTS.host}:${ENDPOINTS.surreal}`;

test("parseArgs parses smoke options with defaults", () => {
  const args = parseArgs([
    "--smoke",
    "--endpoint", DEFAULT_WS_ENDPOINT,
    "--username", "root",
    "--password", "secret",
    "--migrations-dir", "crates/platform/storage/phoenix-storage-schema/migrations",
    "--command", "echo ok",
  ]);
  assert.equal(args.mode, "smoke");
  assert.equal(args.endpoint, DEFAULT_WS_ENDPOINT);
  assert.equal(args.username, "root");
  assert.equal(args.password, "secret");
  assert.equal(args.command, "echo ok");
  assert.equal(args.migrationsDir, "crates/platform/storage/phoenix-storage-schema/migrations");
});

test("parseArgs defaults to lint mode", () => {
  const args = parseArgs([]);
  assert.equal(args.mode, "lint");
  assert.equal(args.endpoint, DEFAULT_WS_ENDPOINT);
  assert.equal(args.namespace, DEFAULT_NS);
  assert.match(args.database, /^mig_smoke_/);
});

test("parseArgs rejects unknown argument", () => {
  assert.throws(() => parseArgs(["--nope"]), /Unknown argument/);
});

test("toHttpEndpoint converts ws/wss endpoints to http/https", () => {
  assert.equal(toHttpEndpoint(DEFAULT_WS_ENDPOINT), DEFAULT_HTTP_ENDPOINT);
  assert.equal(toHttpEndpoint("wss://db.example.com:443/rpc"), "https://db.example.com:443/rpc");
  assert.equal(toHttpEndpoint(`http://localhost:${ENDPOINTS.surreal}`), `http://localhost:${ENDPOINTS.surreal}`);
});

test("randomIdent uses prefix and safe characters", () => {
  const value = randomIdent("mig_smoke");
  assert.match(value, /^mig_smoke_[a-z0-9_]+$/);
});

test("isDestructiveStatement detects destructive SQL rules", () => {
  assert.equal(isDestructiveStatement("DROP TABLE foo;"), "DROP_TABLE");
  assert.equal(isDestructiveStatement("REMOVE FIELD IF EXISTS x ON t;"), "REMOVE_FIELD");
  assert.equal(isDestructiveStatement("DELETE user WHERE id = 1;"), "DELETE");
  assert.equal(isDestructiveStatement("TRUNCATE TABLE t;"), "TRUNCATE");
  assert.equal(isDestructiveStatement("DEFINE TABLE foo;"), null);
  assert.equal(isDestructiveStatement("-- REMOVE TABLE old"), null);
});

test("scanSqlText ignores comments and captures line numbers", () => {
  const findings = scanSqlText(
    "-- comment\nDEFINE TABLE ok;\nREMOVE INDEX IF EXISTS idx ON t;\n/* DROP TABLE hidden */\nDROP TABLE old;\n",
    "0001_test.surql",
  );
  assert.deepEqual(findings.map((f) => ({ rule: f.rule, line: f.line })), [
    { rule: "REMOVE_INDEX", line: 3 },
    { rule: "DROP_TABLE", line: 5 },
  ]);
});

test("scanMigrationDir respects allowlist entries", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mig-lint-"));
  fs.writeFileSync(path.join(dir, "0001_ok.surql"), "DEFINE TABLE x;\n", "utf8");
  fs.writeFileSync(path.join(dir, "0002_bad.surql"), "REMOVE TABLE old;\nDROP FIELD y ON t;\n", "utf8");
  const allowlistPath = path.join(dir, "allow.json");
  fs.writeFileSync(allowlistPath, JSON.stringify({
    allow: [
      { file: "0002_bad.surql", rule: "REMOVE_TABLE", reason: "legacy cleanup" },
    ],
  }), "utf8");

  const allowlist = loadAllowlist(allowlistPath);
  const result = scanMigrationDir(dir, { allowlist });
  assert.deepEqual(result.findings.map((f) => ({ file: f.file, rule: f.rule })), [
    { file: "0002_bad.surql", rule: "DROP_FIELD" },
  ]);
  assert.equal(result.scannedFiles, 2);
});

test("scanMigrationDir can limit to selected files (new-files mode)", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "mig-lint-"));
  fs.writeFileSync(path.join(dir, "0001_old.surql"), "REMOVE TABLE old;\n", "utf8");
  fs.writeFileSync(path.join(dir, "0002_new.surql"), "DROP TABLE newer;\n", "utf8");

  const result = scanMigrationDir(dir, { onlyFiles: ["0002_new.surql"] });
  assert.deepEqual(result.findings.map((f) => f.file), ["0002_new.surql"]);
  assert.equal(result.scannedFiles, 1);
});

test("buildSurrealSqlHeaders includes namespace/database/auth", () => {
  const headers = buildSurrealSqlHeaders({ ns: DEFAULT_NS, db: "mig_1", username: "root", password: "secret" });
  assert.equal(headers.Accept, "application/json");
  assert.equal(headers.NS, DEFAULT_NS);
  assert.equal(headers.DB, "mig_1");
  assert.match(headers.Authorization, /^Basic /);
});

test("buildSurrealSqlHeaders omits auth when credentials absent", () => {
  const headers = buildSurrealSqlHeaders({ ns: "n", db: "d" });
  assert.equal(headers.Authorization, undefined);
});
