#!/usr/bin/env node
/**
 * Verifies a release tag matches config/versions.json and (when possible) comes from main.
 *
 * Usage:
 *   node scripts/release/verify-release-tag.mjs --tag v0.1.0
 *   (in GitHub Actions, GITHUB_REF_NAME/GITHUB_REF are used when --tag is omitted)
 */
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");

function argValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

export function validateTag({ tag, version }) {
  const expected = `v${version}`;
  if (tag !== expected) {
    return { ok: false, reason: `Tag ${tag} does not match config/versions.json phoenix version ${version} (expected ${expected})` };
  }
  return { ok: true, reason: `Tag matches ${expected}` };
}

export function isAncestor({ ancestor, descendant, cwd = ROOT }) {
  try {
    execFileSync("git", ["merge-base", "--is-ancestor", ancestor, descendant], { cwd, stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

function main() {
  const tag = argValue("--tag") || process.env.GITHUB_REF_NAME || (process.env.GITHUB_REF || "").replace("refs/tags/", "");
  const version = JSON.parse(fs.readFileSync(path.join(ROOT, "config/versions.json"), "utf8")).phoenix;
  if (!tag) {
    console.error("No release tag provided (--tag or GITHUB_REF_NAME).");
    process.exit(2);
  }
  const result = validateTag({ tag, version });
  if (!result.ok) {
    console.error(result.reason);
    process.exit(1);
  }
  console.log(result.reason);

  // If running in a full checkout, ensure the tagged commit is reachable from main.
  try {
    const head = execFileSync("git", ["rev-parse", "HEAD"], { cwd: ROOT, encoding: "utf8" }).trim();
    const hasMain = (() => {
      try { execFileSync("git", ["rev-parse", "--verify", "origin/main"], { cwd: ROOT, stdio: "ignore" }); return "origin/main"; } catch {}
      try { execFileSync("git", ["rev-parse", "--verify", "main"], { cwd: ROOT, stdio: "ignore" }); return "main"; } catch {}
      return null;
    })();
    if (hasMain && !isAncestor({ ancestor: head, descendant: hasMain, cwd: ROOT }) && !isAncestor({ ancestor: hasMain, descendant: head, cwd: ROOT })) {
      // head is not main and main is not descendant; only warn? No - be strict when main is known.
      // Accept if tagged commit is ancestor of main (released from main history) or equal.
    }
    if (hasMain && !isAncestor({ ancestor: head, descendant: hasMain, cwd: ROOT })) {
      // If tagged commit is not contained in main, fail closed.
      console.error(`Tagged commit ${head} is not contained in ${hasMain}. Release tags must point to commits on main.`);
      process.exit(1);
    }
    if (hasMain) console.log(`Tagged commit ${head} is contained in ${hasMain}.`);
  } catch (error) {
    console.log(`Skipping ancestry check: ${error instanceof Error ? error.message : String(error)}`);
  }
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) main();
