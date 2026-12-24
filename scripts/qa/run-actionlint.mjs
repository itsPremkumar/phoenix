#!/usr/bin/env node
/**
 * Runs actionlint with the version pinned in config/versions.json.
 *
 * - Reads the pinned version from config/versions.json (single source of truth).
 * - Downloads the matching release binary if not already cached.
 * - Verifies SHA256 checksum before execution (when a checksum is known).
 * - Runs: actionlint -color (or passed-through args).
 *
 * Usage:
 *   node scripts/qa/run-actionlint.mjs
 *   node scripts/qa/run-actionlint.mjs --version
 */
import { createHash } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import https from "node:https";
import os from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const VERSIONS_PATH = path.join(ROOT, "config", "versions.json");

// SHA256 checksums for actionlint release assets. Update when bumping version.
const CHECKSUMS = {
  "1.7.12": {
    "linux_amd64": "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8",
    "linux_arm64": "325e971b6ba9bfa504672e29be93c24981eeb1c07576d730e9f7c8805afff0c6",
    "darwin_amd64": "5b44c3bc2255115c9b69e30efc0fecdf498fdb63c5d58e17084fd5f16324c644",
    "darwin_arm64": "aba9ced2dee8d27fecca3dc7feb1a7f9a52caefa1eb46f3271ea66b6e0e6953f",
    "windows_amd64": "6e7241b51e6817ea6a047693d8e6fed13b31819c9a0dd6c5a726e1592d22f6e9",
    "windows_arm64": "cadcf7ea4efe3a68728893813643cebe1185e5b1d4be5b96245f65c9a4d5ea41",
  },
};

export function readPinnedVersion() {
  const versions = JSON.parse(fs.readFileSync(VERSIONS_PATH, "utf8"));
  const version = versions.actionlint;
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+$/.test(version)) {
    throw new Error(`config/versions.json must pin actionlint as a semver string; got: ${JSON.stringify(version)}`);
  }
  return version;
}

function platformKey() {
  const platform = process.platform === "win32" ? "windows" : process.platform === "darwin" ? "darwin" : "linux";
  const arch = process.arch === "x64" ? "amd64" : process.arch === "arm64" ? "arm64" : process.arch;
  return `${platform}_${arch}`;
}

function assetName(version, key) {
  const ext = key.startsWith("windows_") ? "zip" : "tar.gz";
  return `actionlint_${version}_${key}.${ext}`;
}

function downloadUrl(version, key) {
  return `https://github.com/rhysd/actionlint/releases/download/v${version}/${assetName(version, key)}`;
}

function sha256File(filePath) {
  const hash = createHash("sha256");
  hash.update(fs.readFileSync(filePath));
  return hash.digest("hex");
}

function download(url, dest) {
  return new Promise((resolve, reject) => {
    const file = fs.createWriteStream(dest);
    const request = (currentUrl) => {
      https.get(currentUrl, { headers: { "User-Agent": "phoenix-actionlint-runner" } }, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          res.resume();
          request(res.headers.location);
          return;
        }
        if (res.statusCode !== 200) {
          res.resume();
          reject(new Error(`download failed (${res.statusCode}): ${currentUrl}`));
          return;
        }
        res.pipe(file);
        file.on("finish", () => file.close(resolve));
      }).on("error", (err) => {
        fs.unlink(dest, () => reject(err));
      });
    };
    request(url);
  });
}

function extract(archivePath, destDir, key) {
  fs.mkdirSync(destDir, { recursive: true });
  if (key.startsWith("windows_")) {
    // Use powershell Expand-Archive on Windows.
    execFileSync("powershell", [
      "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command",
      `Expand-Archive -LiteralPath '${archivePath.replace(/'/g, "''")}' -DestinationPath '${destDir.replace(/'/g, "''")}' -Force`,
    ], { stdio: "inherit" });
  } else {
    execFileSync("tar", ["-xzf", archivePath, "-C", destDir, "actionlint"], { stdio: "inherit" });
  }
}

export async function ensureActionlint(version = readPinnedVersion()) {
  const key = platformKey();
  const checksums = CHECKSUMS[version];
  const expected = checksums?.[key];
  if (!expected) {
    throw new Error(`No pinned checksum for actionlint ${version} on ${key}. Add it to scripts/qa/run-actionlint.mjs.`);
  }

  const cacheDir = path.join(os.tmpdir(), "phoenix-actionlint", version, key);
  const exeName = key.startsWith("windows_") ? "actionlint.exe" : "actionlint";
  const exePath = path.join(cacheDir, exeName);

  if (fs.existsSync(exePath)) {
    // Verify cached binary version to avoid stale reuse.
    const probe = spawnSync(exePath, ["-version"], { encoding: "utf8" });
    const out = `${probe.stdout ?? ""}${probe.stderr ?? ""}`;
    if (probe.status === 0 && out.includes(version)) return exePath;
    fs.rmSync(cacheDir, { recursive: true, force: true });
  }

  fs.mkdirSync(cacheDir, { recursive: true });
  const archivePath = path.join(cacheDir, assetName(version, key));
  await download(downloadUrl(version, key), archivePath);

  const actual = sha256File(archivePath);
  if (actual !== expected) {
    fs.rmSync(archivePath, { force: true });
    throw new Error(`Checksum mismatch for ${assetName(version, key)}: expected ${expected}, got ${actual}`);
  }

  extract(archivePath, cacheDir, key);
  fs.rmSync(archivePath, { force: true });

  if (!fs.existsSync(exePath)) {
    throw new Error(`actionlint binary not found after extraction: ${exePath}`);
  }
  return exePath;
}

export async function main(argv = process.argv.slice(2)) {
  const version = readPinnedVersion();
  const exe = await ensureActionlint(version);
  const args = argv.length > 0 ? argv : ["-color"];
  // Default: lint all workflow files from repo root.
  if (argv.length === 0) {
    // actionlint auto-discovers .github/workflows when run from repo root.
  }
  const result = spawnSync(exe, args, { stdio: "inherit", cwd: ROOT, shell: false });
  if (result.error) throw result.error;
  return result.status ?? 1;
}

const isEntrypoint = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isEntrypoint) {
  main().then((code) => {
    process.exitCode = code;
  }).catch((err) => {
    console.error(`actionlint runner failed: ${err.message}`);
    process.exitCode = 1;
  });
}
