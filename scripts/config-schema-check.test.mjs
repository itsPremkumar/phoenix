import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { validateConfigSchema } from "./config-schema-check.mjs";

function fixture(t) {
  const parent = process.env.LOCALAPPDATA
    ? join(process.env.LOCALAPPDATA, "Temp/opencode")
    : join(tmpdir(), "opencode");
  mkdirSync(parent, { recursive: true });
  const root = mkdtempSync(join(parent, "phoenix-config-schema-"));
  mkdirSync(join(root, "config"), { recursive: true });
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

function quiet(run) {
  const original = console.log;
  console.log = () => {};
  try {
    return run();
  } finally {
    console.log = original;
  }
}

const schema = {
  schemaVersion: 1,
  files: [
    {
      id: "sample",
      path: "config/sample.json",
      rule: {
        kind: "object",
        required: ["host", "port"],
        properties: {
          host: { kind: "host", maxLength: 253 },
          port: { kind: "port" },
        },
      },
    },
  ],
  directories: [],
};

test("the generated-schema gate accepts a valid config", (t) => {
  const root = fixture(t);
  writeFileSync(
    join(root, "config/sample.json"),
    JSON.stringify({ host: "127.0.0.1", port: 8181 }),
  );
  assert.deepEqual(quiet(() => validateConfigSchema(root, schema)), {
    passed: 1,
    failed: 0,
  });
});

test("the generated-schema gate fails a missing key", (t) => {
  const root = fixture(t);
  writeFileSync(join(root, "config/sample.json"), JSON.stringify({ host: "127.0.0.1" }));
  assert.equal(quiet(() => validateConfigSchema(root, schema)).failed, 1);
});

test("the generated-schema gate fails a drifted port value", (t) => {
  const root = fixture(t);
  writeFileSync(join(root, "config/sample.json"), JSON.stringify({ host: "127.0.0.1", port: 0 }));
  assert.equal(quiet(() => validateConfigSchema(root, schema)).failed, 1);
});

test("the generated-schema gate fails a URL delimiter in the host", (t) => {
  const root = fixture(t);
  writeFileSync(
    join(root, "config/sample.json"),
    JSON.stringify({ host: "https://example.test", port: 8181 }),
  );
  assert.equal(quiet(() => validateConfigSchema(root, schema)).failed, 1);
});
