import test from "node:test";
import assert from "node:assert/strict";

import { replaceJsonVersion, replaceTomlVersion, replaceWingetVersion } from "./sync-version.mjs";

test("toml replacement is section scoped and preserves everything else", () => {
  const text = '[package]\nname = "x"\nversion = "0.1.0"\n\n[dependencies]\nfoo = { version = "9" }\n';
  const out = replaceTomlVersion(text, "package", "0.2.0");
  assert.match(out, /\[package\]\nname = "x"\nversion = "0\.2\.0"/);
  assert.match(out, /foo = \{ version = "9" \}/);
});

test("toml replacement preserves CRLF line endings", () => {
  const text = '[workspace.package]\r\nversion = "0.1.0"\r\nedition = "2021"\r\n';
  const out = replaceTomlVersion(text, "workspace.package", "0.2.0");
  assert.equal(out, '[workspace.package]\r\nversion = "0.2.0"\r\nedition = "2021"\r\n');
});

test("json replacement only changes the top-level version key", () => {
  const text = '{\n  "name": "x",\n  "version": "0.1.0",\n  "dependencies": { "y": "0.1.0" }\n}\n';
  const out = replaceJsonVersion(text, "0.2.0");
  assert.match(out, /"version": "0\.2\.0"/);
  assert.match(out, /"y": "0\.1\.0"/);
});

test("json replacement refuses ambiguous documents", () => {
  const text = '{\n  "version": "0.1.0",\n  "nested": { "version": "0.1.0" }\n}\n';
  assert.throws(() => replaceJsonVersion(text, "0.2.0"), /exactly one/);
});

test("winget template rewrites every version reference together", () => {
  const text =
    "PackageVersion: 0.1.0\n" +
    "    InstallerUrl: https://github.com/x/y/releases/download/v0.1.0/Phoenix_0.1.0_x64-setup.exe\n";
  const out = replaceWingetVersion(text, "0.2.0");
  assert.match(out, /^PackageVersion: 0\.2\.0$/m);
  assert.match(out, /download\/v0\.2\.0\/Phoenix_0\.2\.0_x64-setup\.exe/);
});
