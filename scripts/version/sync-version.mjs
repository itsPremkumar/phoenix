#!/usr/bin/env node
// Single-source the Phoenix product version.
//
// `config/versions.json` is the authority (the same file that pins Node, Bun,
// Rust and SurrealDB). The fields below cannot read JSON at build time, so this
// script is the only writer for them:
//
//   node scripts/version/sync-version.mjs          # propagate
//   node scripts/version/sync-version.mjs --check  # blocking drift gate
//
// Never edit a derived manifest by hand: the next sync overwrites it and the
// check fails first. Historical docs, test fixtures and mock version strings
// are deliberately out of scope.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import process from "node:process";

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = resolve(SCRIPT_DIR, "../..");
const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const SKIP_DIRS = new Set([".git", "node_modules", "target", "vendor", "dist"]);

/** Read and validate the product version from `config/versions.json`. */
export function readProductVersion(root) {
  const path = join(root, "config", "versions.json");
  const raw = readFileSync(path, "utf8").replace(/^\uFEFF/, "");
  const parsed = JSON.parse(raw);
  const version = parsed.phoenix;
  if (typeof version !== "string" || !SEMVER.test(version)) {
    throw new Error(
      `${path}: "phoenix" must be a semver string, found ${JSON.stringify(version)}`,
    );
  }
  return version;
}

function newlineOf(text) {
  return text.includes("\r\n") ? "\r\n" : "\n";
}

/**
 * Replace the `version` key inside one TOML table, leaving dependency tables
 * and line endings untouched. Throws unless exactly one key is found.
 */
export function replaceTomlVersion(text, section, version) {
  const newline = newlineOf(text);
  const lines = text.split(newline);
  let current = null;
  let replaced = 0;
  for (let index = 0; index < lines.length; index += 1) {
    const header = lines[index].match(/^\s*\[([^\]]+)\]\s*$/);
    if (header) {
      current = header[1].trim();
      continue;
    }
    if (current !== section) continue;
    const key = lines[index].match(/^(\s*version\s*=\s*")([^"]*)(".*)$/);
    if (key) {
      lines[index] = `${key[1]}${version}${key[3]}`;
      replaced += 1;
    }
  }
  if (replaced !== 1) {
    throw new Error(
      `expected exactly one version in [${section}], found ${replaced}`,
    );
  }
  return lines.join(newline);
}

/** Read a string key from one TOML table without parsing the whole file. */
function tomlSectionValue(text, section, key) {
  let current = null;
  for (const line of text.split(/\r?\n/)) {
    const header = line.match(/^\s*\[([^\]]+)\]\s*$/);
    if (header) {
      current = header[1].trim();
      continue;
    }
    if (current !== section) continue;
    const match = line.match(new RegExp(`^\\s*${key}\\s*=\\s*"([^"]*)"`));
    if (match) return match[1];
  }
  return null;
}

/**
 * Replace the single top-level `"version"` string in a pretty-printed JSON
 * document. Throws when the key is missing or appears more than once so the
 * wrong field can never be edited.
 */
export function replaceJsonVersion(text, version) {
  const pattern = /("version"\s*:\s*")([^"]*)(")/g;
  const matches = [...text.matchAll(pattern)];
  if (matches.length !== 1) {
    throw new Error(`expected exactly one "version" key, found ${matches.length}`);
  }
  return text.replace(pattern, `$1${version}$3`);
}

export function replaceWingetVersion(text, version) {
  const rules = [
    [/^PackageVersion:.*$/m, `PackageVersion: ${version}`],
    [/(\/releases\/download\/v)[^/]+(\/)/, `$1${version}$2`],
    [/(Phoenix_)[^_]+(_x64-setup\.exe)/, `$1${version}$2`],
  ];
  let result = text;
  for (const [pattern, replacement] of rules) {
    const flags = pattern.flags.includes("m") ? "gm" : "g";
    const matches = [...result.matchAll(new RegExp(pattern.source, flags))];
    if (matches.length !== 1) {
      throw new Error(
        `expected exactly one winget match for ${pattern}, found ${matches.length}`,
      );
    }
    result = result.replace(pattern, replacement);
  }
  return result;
}

function readPublisher(root) {
  const path = join(root, "config", "repo.json");
  const publisher = JSON.parse(
    readFileSync(path, "utf8").replace(/^\uFEFF/, ""),
  ).publisher;
  if (typeof publisher !== "string" || publisher.length === 0) {
    throw new Error(`${path}: "publisher" must be a non-empty string`);
  }
  return publisher;
}

function targets(root) {
  return [
    {
      file: "Cargo.toml",
      transform: (text, version) =>
        replaceTomlVersion(text, "workspace.package", version),
    },
    {
      file: "frontend/package.json",
      transform: (text, version) => replaceJsonVersion(text, version),
    },
    {
      file: "frontend/src-tauri/tauri.conf.json",
      transform: (text, version) => replaceJsonVersion(text, version),
    },
    {
      file: "frontend/src-tauri/Cargo.toml",
      transform: (text, version) => replaceTomlVersion(text, "package", version),
    },
    {
      file: "apps/downloader/Cargo.toml",
      transform: (text, version) => replaceTomlVersion(text, "package", version),
    },
    {
      file: "crates/plugins/scheduling/phoenix-workflow/Cargo.toml",
      transform: (text, version) => replaceTomlVersion(text, "package", version),
    },
    {
      file: `deploy/winget/${readPublisher(root)}.Phoenix.yaml`,
      transform: replaceWingetVersion,
    },
  ];
}

// Exact, reviewed files that legitimately contain the product version for
// version-comparison tests or prompt copy. Everything else under src/ must use
// env!("CARGO_PKG_VERSION").
const SOURCE_ALLOWLIST = new Set([
  "crates/platform/runtime/phoenix-runtime/src/update_core/mod.rs",
  "crates/plugins/desktop/phoenix-agent-terminal-ui/src/daemon_reconnect.rs",
  "crates/hosts/phoenix-api-integrations/src/command_handlers.rs",
]);

function* walk(dir) {
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (SKIP_DIRS.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(full);
    else if (entry.isFile()) yield full;
  }
}

function slash(path) {
  return path.split("\\").join("/");
}

function scanDuplicatePackageVersions(root, version, ownedTargets) {
  const owned = new Set(ownedTargets.map((target) => target.file));
  const violations = [];
  for (const dirName of ["crates", "apps", "frontend"]) {
    for (const path of walk(join(root, dirName))) {
      if (!path.endsWith("Cargo.toml")) continue;
      const file = slash(relative(root, path));
      if (owned.has(file)) continue;
      const declared = tomlSectionValue(readFileSync(path, "utf8"), "package", "version");
      if (declared === version) {
        violations.push(
          `${file}: [package] version = "${version}" duplicates the product version; use version.workspace = true`,
        );
      }
    }
  }
  return violations;
}

function scanSourceVersions(root, version) {
  const violations = [];
  for (const dirName of ["crates", "apps", "frontend"]) {
    for (const path of walk(join(root, dirName))) {
      if (!path.endsWith(".rs")) continue;
      const file = slash(relative(root, path));
      if (!file.includes("/src/") || SOURCE_ALLOWLIST.has(file)) continue;
      const lines = readFileSync(path, "utf8").split(/\r?\n/);
      lines.forEach((line, index) => {
        if (line.includes(`"${version}"`)) {
          violations.push(
            `${file}:${index + 1}: hardcoded product version; use env!("CARGO_PKG_VERSION")`,
          );
        }
      });
    }
  }
  return violations;
}

function refreshLockfiles(root) {
  const probe = spawnSync("cargo", ["--version"], {
    encoding: "utf8",
  });
  if (probe.error || probe.status !== 0) {
    console.log(
      "cargo not available; lockfiles not refreshed. Run `cargo update --workspace` in each workspace after a bump.",
    );
    return 0;
  }
  let status = 0;
  for (const workspace of [".", "frontend/src-tauri", "apps/downloader"]) {
    const cwd = resolve(root, workspace);
    if (!existsSync(join(cwd, "Cargo.toml"))) continue;
    const lock = join(cwd, "Cargo.lock");
    const before = existsSync(lock) ? readFileSync(lock, "utf8") : null;
    const result = spawnSync("cargo", ["update", "--workspace"], {
      cwd,
      encoding: "utf8",
    });
    if (result.status !== 0) {
      console.error(
        `cargo update --workspace failed in ${workspace}: ${(result.stderr || "").trim()}`,
      );
      status = 1;
      continue;
    }
    const after = existsSync(lock) ? readFileSync(lock, "utf8") : null;
    console.log(
      `${workspace === "." ? "Cargo.lock" : `${workspace}/Cargo.lock`}: ${before === after ? "unchanged" : "updated"}`,
    );
  }
  return status;
}

function main() {
  const args = process.argv.slice(2);
  const check = args.includes("--check");
  const rootIndex = args.indexOf("--root");
  const root = rootIndex >= 0 ? resolve(args[rootIndex + 1]) : DEFAULT_ROOT;
  const version = readProductVersion(root);
  const targetsForRoot = targets(root);

  const drifted = [];
  for (const target of targetsForRoot) {
    const path = join(root, target.file);
    const text = readFileSync(path, "utf8");
    const expected = target.transform(text, version);
    if (expected === text) continue;
    if (check) {
      drifted.push(`${target.file}: expected product version ${version}`);
    } else {
      writeFileSync(path, expected);
      console.log(`updated ${target.file}`);
    }
  }

  if (check) {
    const violations = [
      ...drifted,
      ...scanDuplicatePackageVersions(root, version, targetsForRoot),
      ...scanSourceVersions(root, version),
    ];
    if (violations.length > 0) {
      console.error(`version check: ${violations.length} violation(s)`);
      for (const violation of violations) console.error(`  ${violation}`);
      process.exitCode = 1;
      return;
    }
    console.log("version check: clean");
    return;
  }

  process.exitCode = refreshLockfiles(root);
}

if (
  process.argv[1] &&
  resolve(process.argv[1]).toLowerCase() === fileURLToPath(import.meta.url).toLowerCase()
) {
  main();
}
