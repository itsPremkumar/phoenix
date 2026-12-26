import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { listTrackedFiles } from "./tracked-files.mjs";

test("repository fact scans include indexed files and ignore untracked work", (t) => {
  const root = mkdtempSync(join(tmpdir(), "phoenix-doc-tracked-files-"));
  t.after(() => rmSync(root, { recursive: true, force: true, maxRetries: 3 }));
  execFileSync("git", ["init", "-q"], { cwd: root });
  mkdirSync(join(root, "crates", "tracked"), { recursive: true });
  mkdirSync(join(root, "crates", "untracked"), { recursive: true });
  writeFileSync(join(root, "crates", "tracked", "Cargo.toml"), "[package]\nname = \"tracked\"\n");
  writeFileSync(join(root, "crates", "untracked", "Cargo.toml"), "[package]\nname = \"untracked\"\n");
  execFileSync("git", ["add", "crates/tracked/Cargo.toml"], { cwd: root });

  const tracked = listTrackedFiles(root);
  assert.equal(tracked.has("crates/tracked/Cargo.toml"), true);
  assert.equal(tracked.has("crates/untracked/Cargo.toml"), false);
});
