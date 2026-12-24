import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { checkWorkflowSource, scanWorkflowFile, scanWorkflowDir } from "./check-workflow-pins.mjs";

function tmpDir() {
  return fs.mkdtempSync(path.join(os.tmpdir(), "wf-pins-"));
}

function write(dir, name, content) {
  const p = path.join(dir, name);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, content, "utf8");
  return p;
}

test("passes when actions are SHA-pinned and permissions exist", () => {
  const src = `name: CI
on: [push]
permissions:
  contents: read
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5 # v4
      - uses: ./local/action
      - name: Run
        run: echo hi
`;
  const findings = checkWorkflowSource(src, "wf.yml");
  assert.deepEqual(findings, []);
});

test("fails when uses is pinned to mutable tag", () => {
  const src = `name: CI
on: [push]
permissions: read-all
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
`;
  const findings = checkWorkflowSource(src, ".github/workflows/ci.yml");
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /not pinned to a full SHA/i);
  assert.equal(findings[0].file, ".github/workflows/ci.yml");
  assert.equal(findings[0].line, 8);
});

test("fails when top-level permissions key is missing", () => {
  const src = `name: CI
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5 # v4
`;
  const findings = checkWorkflowSource(src, "ci.yml");
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /missing top-level permissions/i);
  assert.equal(findings[0].line, 1);
});

test("reports both missing permissions and unpinned uses", () => {
  const src = `name: CI
on: [push]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@34e114876b0b11c390a56381ad16ebd13914f8d5
`;
  const findings = checkWorkflowSource(src, "ci.yml");
  assert.equal(findings.length, 2);
  assert.match(findings[0].message, /missing top-level permissions/i);
  assert.match(findings[1].message, /actions\/checkout@v4/);
});

test("allows local actions and docker uses? docker is not local but treated as unpinned ref without sha", () => {
  const src = `name: CI
on: [push]
permissions: {}
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: ./scripts/my-action
      - uses: docker://alpine:3.20
`;
  const findings = checkWorkflowSource(src, "ci.yml");
  // docker://alpine:3.20 has no @40-hex sha -> should fail (not local, not sha pinned)
  assert.equal(findings.length, 1);
  assert.match(findings[0].message, /docker:\/\/alpine:3.20/);
});

test("scanWorkflowFile reads file and returns findings", () => {
  const dir = tmpDir();
  const p = write(dir, "wf.yml", `name: CI
on: push
jobs:
  x:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
`);
  const findings = scanWorkflowFile(p);
  assert.equal(findings.length, 2); // missing permissions + unpinned
  assert.equal(findings[0].file, p);
});

test("scanWorkflowDir scans yml/yaml files only", () => {
  const dir = tmpDir();
  write(dir, "a.yml", `name: A
on: push
permissions: read-all
jobs:
  x:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5
`);
  write(dir, "b.yaml", `name: B
on: push
jobs:
  x:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5
`);
  write(dir, "README.md", `uses: something@v1`);
  const findings = scanWorkflowDir(dir);
  // b.yaml missing permissions
  assert.equal(findings.length, 1);
  assert.match(findings[0].file, /b\.yaml$/);
  assert.match(findings[0].message, /missing top-level permissions/i);
});

test("accepts SHA with trailing comment and allows quoted uses", () => {
  const src = `name: CI
on: push
permissions:
  contents: read
jobs:
  x:
    runs-on: ubuntu-latest
    steps:
      - uses: "actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5" # v4.3.1
      - uses: 'actions/setup-node@49933ea5288caeca8642d1e84afbd3f7d6820020' # v4
`;
  const findings = checkWorkflowSource(src, "wf.yml");
  assert.deepEqual(findings, []);
});

test("ignores uses inside comments", () => {
  const src = `name: CI
on: push
permissions: read-all
jobs:
  x:
    runs-on: ubuntu-latest
    steps:
      # uses: actions/checkout@v4
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5
`;
  const findings = checkWorkflowSource(src, "wf.yml");
  assert.deepEqual(findings, []);
});
