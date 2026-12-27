/** Package a completed build without overwriting an install, its data, or its assets. */
import { createHash, randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { chmodSync, constants, copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { pathToFileURL } from "node:url";
import { ROOT, inspectRepository } from "../inventory/production-inventory.mjs";
import { verificationFrontendArtifact } from "./frontend-artifact.mjs";
import { fileDigest } from "../lib/digest.mjs";

const MANIFEST = "build-manifest.json";
const MAX_MANIFEST_BYTES = 2 * 1024 * 1024;
const MUTABLE_ENTRIES = new Set(["state", "workspace", "phoenix.toml", ".env"]);
// The tracked reference profile lives under deploy/. The legacy config/ path
// is kept as a hermetic-fixture fallback only; both candidates are
// fingerprinted so a write to either during packaging is still detected.
const PRODUCTION_PROFILE_CANDIDATES = ["deploy/phoenix.production.toml", "config/phoenix.production.toml"];

export function parseOptions(args) {
  const options = { profile: "debug", frontendDist: null, outputRoot: join(ROOT, "target", "production"), bunVersion: null };
  const seen = new Set();
  for (let index = 0; index < args.length; index++) {
    const key = args[index];
    if (seen.has(key)) throw new Error(`Duplicate packaging option ${key}`);
    seen.add(key);
    if (!["--profile", "--frontend-dist", "--output-root", "--bun-version"].includes(key)) throw new Error(`Unknown packaging option ${key}`);
    const value = args[++index];
    if (!value || value.startsWith("--")) throw new Error(`Missing value for ${key}`);
    if (key === "--profile") options.profile = value;
    if (key === "--frontend-dist") options.frontendDist = value;
    if (key === "--output-root") options.outputRoot = resolve(value);
    if (key === "--bun-version") options.bunVersion = value;
  }
  if (!["debug", "release"].includes(options.profile)) throw new Error("Profile must be debug or release");
  if (!options.frontendDist) throw new Error("A completed dedicated --frontend-dist is required");
  if (options.bunVersion && !/^\d+\.\d+\.\d+$/.test(options.bunVersion)) throw new Error("Invalid observed Bun version");
  return options;
}

function refuseLinks(path) {
  for (let current = resolve(path); ; current = dirname(current)) {
    if (existsSync(current) && lstatSync(current).isSymbolicLink()) throw new Error("Package paths must not use symbolic links or junctions");
    if (dirname(current) === current) break;
  }
}

function packageFiles(directory, expectedPaths = null) {
  const files = [];
  const visit = (path) => {
    for (const entry of readdirSync(path, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en"))) {
      // Installation data and operator credentials are not build inputs. Do not
      // traverse or hash them, especially while a datastore is open.
      if (path === directory && MUTABLE_ENTRIES.has(entry.name)) continue;
      const target = join(path, entry.name);
      const stat = lstatSync(target);
      if (stat.isSymbolicLink()) throw new Error("Package contents must not use symbolic links or junctions");
      if (stat.isDirectory()) visit(target);
      else {
        if (!stat.isFile()) throw new Error("Package contains a non-regular file");
        const name = relative(directory, target).split(sep).join("/");
        if (name !== MANIFEST) {
          if (expectedPaths && !expectedPaths.has(name)) throw new Error("Package bytes do not match the build manifest");
          files.push({ path: name, bytes: stat.size, sha256: fileDigest(target) });
        }
      }
    }
  };
  refuseLinks(directory);
  visit(directory);
  return files;
}

function copy(source, destination) {
  refuseLinks(source);
  if (!lstatSync(source).isFile()) throw new Error("A package input is not a regular file");
  mkdirSync(dirname(destination), { recursive: true });
  copyFileSync(source, destination, constants.COPYFILE_EXCL);
}

function packagingFingerprint(root) {
  // The source inventory intentionally has a narrower boundary than deployment
  // packaging. Bind configuration, launch/build definitions and instructions too.
  // Image entrypoints live under deploy/; the build context stays the repo root.
  // The Wave-3 runtime-editable authorities that packageProduction stages into
  // every package are packaging inputs: a silent change to any of them must
  // invalidate the packaging fingerprint (T7).
  const paths = [...PRODUCTION_PROFILE_CANDIDATES, ".env.example", "docs/implementation/PRODUCTION_PACKAGING.md",
    "deploy/Dockerfile.production", "deploy/Dockerfile.frontend", "deploy/docker-compose.yml",
    "powershell/build/build-production.ps1", "powershell/shared/Phoenix.Build.ps1",
    "powershell/shared/Phoenix.Config.ps1", "powershell/shared/Phoenix.Frontend.ps1",
    ".github/workflows/production-verification.yml",
    "config/models.toml", "config/providers.toml",
    "config/generated/model-catalog.json", "config/generated/model-pricing.json", "config/generated/catalog-manifest.json",
    "config/operator/models.example.toml", "config/catalogs/voice_models.json"];
  return createHash("sha256").update(paths.map((path) => {
    const file = join(root, path);
    refuseLinks(file);
    return `${path}\0${existsSync(file) ? fileDigest(file) : "absent"}`;
  }).join("\n")).digest("hex");
}

export const WINDOWS_LAUNCHER = `# Launch this installation; never adopt a global Phoenix process.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
if (-not (Test-Path -LiteralPath (Join-Path $root 'phoenix.toml') -PathType Leaf)) {
    throw 'Copy phoenix.toml.example to phoenix.toml before packaging.'
}
if (-not (Test-Path -LiteralPath (Join-Path $root 'frontend/dist/index.html') -PathType Leaf)) {
    throw 'The packaged frontend is missing. Restore the verified package.'
}
$env:PHOENIX_CONFIG = Join-Path $root 'phoenix.toml'
$env:PHOENIX_FRONTEND_DIR = Join-Path $root 'frontend/dist'
$env:PHOENIX_HOME = Join-Path $root 'state'
New-Item -ItemType Directory -Force -Path (Join-Path $root 'workspace') | Out-Null
Push-Location $root
try {
    & (Join-Path $root 'phoenix.exe') serve
    $code = $LASTEXITCODE
} finally { Pop-Location }
exit $code
`;

export const UNIX_LAUNCHER = `#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ ! -f "$here/phoenix.toml" ]; then
    echo 'Copy phoenix.toml.example to phoenix.toml before packaging.' >&2
    exit 1
fi
if [ ! -f "$here/frontend/dist/index.html" ]; then
    echo 'The packaged frontend is missing. Restore the verified package.' >&2
    exit 1
fi
export PHOENIX_CONFIG="$here/phoenix.toml"
export PHOENIX_FRONTEND_DIR="$here/frontend/dist"
export PHOENIX_HOME="$here/state"
mkdir -p "$here/workspace"
cd "$here"
exec "$here/phoenix" serve
`;

/** This is build evidence, never a certificate of runtime or complete feature parity. */
export function packageProduction({ root = ROOT, profile = "debug", frontendDist, outputRoot = join(root, "target", "production"), platform = process.platform, inspect = inspectRepository, toolVersions = null, targetDir = process.env.CARGO_TARGET_DIR || process.env.PHOENIX_TARGET_DIR || join(root, "target") }) {
  if (!["debug", "release"].includes(profile)) throw new Error("Profile must be debug or release");
  const artifact = verificationFrontendArtifact(root, frontendDist);
  const before = inspect(root);
  const packagingInputs = packagingFingerprint(root);
  if (artifact.sourceFingerprint !== before.verification_input_fingerprint) throw new Error("Source inputs changed since the frontend build; rebuild a fresh dedicated artifact");
  if (typeof before.source_state?.head !== "string" || !before.source_state.head) throw new Error("A source revision is required for build provenance");
  const binaryName = platform === "win32" ? "phoenix.exe" : "phoenix";
  const binary = join(targetDir, profile, binaryName);
  refuseLinks(binary);
  if (!existsSync(binary) || !lstatSync(binary).isFile()) throw new Error(`Build the actual ${binaryName} executable for profile ${profile} before packaging`);
  refuseLinks(outputRoot);
  mkdirSync(outputRoot, { recursive: true });
  const directory = join(outputRoot, `phoenix-${platform}-${profile}-${randomUUID()}`);
  mkdirSync(directory); // Exclusive new install directory: never reuse a previous package.
  copy(binary, join(directory, binaryName));
  const frontendReceipt = JSON.parse(readFileSync(join(artifact.directory, "artifact.json"), "utf8"));
  for (const file of frontendReceipt.files) copy(join(artifact.directory, file.path), join(directory, "frontend", "dist", file.path));
  copy(join(artifact.directory, "artifact.json"), join(directory, "frontend", "artifact.json"));
  const profileSource = PRODUCTION_PROFILE_CANDIDATES.map((rel) => join(root, rel)).find((file) => existsSync(file));
  if (!profileSource) throw new Error("deploy/phoenix.production.toml is required for packaging");
  copy(profileSource, join(directory, "phoenix.toml.example"));
  // Runtime-editable model/provider/voice authorities (Wave 3: no longer compiled in).
  // The package layout is the READER contract, not the repository layout:
  // - phoenix-config's locator finds `config/{models,providers}.toml` and the
  //   operator template `config/operator/models.example.toml` beside the binary;
  // - phoenix-models, phoenix-provider-contracts and phoenix-core read
  //   `config/generated/{model-catalog,model-pricing}.json`;
  // - phoenix-voice reads `config/catalogs/voice_models.json`.
  // Staging the generated caches flat under `config/` made a packaged install
  // silently fall back to compiled defaults (audit P0 #4). catalog-manifest.json
  // is build-time provenance with no runtime reader: it stays out of the package
  // (the package manifest already hashes every shipped byte).
  mkdirSync(join(directory, "config", "generated"), { recursive: true });
  copy(join(root, "config", "models.toml"), join(directory, "config", "models.toml"));
  copy(join(root, "config", "providers.toml"), join(directory, "config", "providers.toml"));
  copy(join(root, "config", "generated", "model-catalog.json"), join(directory, "config", "generated", "model-catalog.json"));
  copy(join(root, "config", "generated", "model-pricing.json"), join(directory, "config", "generated", "model-pricing.json"));
  mkdirSync(join(directory, "config", "operator"), { recursive: true });
  copy(join(root, "config", "operator", "models.example.toml"), join(directory, "config", "operator", "models.example.toml"));
  mkdirSync(join(directory, "config", "catalogs"), { recursive: true });
  copy(join(root, "config", "catalogs", "voice_models.json"), join(directory, "config", "catalogs", "voice_models.json"));
  copy(join(root, ".env.example"), join(directory, ".env.example"));
  copy(join(root, "docs", "implementation", "PRODUCTION_PACKAGING.md"), join(directory, "README.md"));
  const launcher = platform === "win32" ? "start.ps1" : "start.sh";
  writeFileSync(join(directory, launcher), platform === "win32" ? WINDOWS_LAUNCHER : UNIX_LAUNCHER, { flag: "wx" });
  if (platform !== "win32") {
    chmodSync(join(directory, binaryName), 0o755);
    chmodSync(join(directory, launcher), 0o755);
  }
  const after = inspect(root);
  if (before.source_state?.head !== after.source_state?.head || before.verification_input_fingerprint !== after.verification_input_fingerprint
      || packagingInputs !== packagingFingerprint(root)) {
    throw new Error(`Verification inputs changed while packaging; incomplete output retained at ${directory}`);
  }
  verificationFrontendArtifact(root, frontendDist);
  const files = packageFiles(directory);
  for (const expected of frontendReceipt.files) {
    const actual = files.find((file) => file.path === `frontend/dist/${expected.path}`);
    if (!actual || actual.bytes !== expected.bytes || actual.sha256 !== expected.sha256) {
      throw new Error(`Frontend bytes changed during packaging; incomplete output retained at ${directory}`);
    }
  }
  const manifest = { schema_version: 1, application: "phoenix", platform, profile,
    architecture: process.arch, tool_versions: toolVersions,
    created_at: new Date().toISOString(), source_commit: before.source_state?.head,
    source_fingerprint: before.verification_input_fingerprint,
    packaging_fingerprint: packagingInputs,
    dirty_paths: before.source_state?.dirty_paths ?? [], frontend_build_id: artifact.buildId,
    production_ready: false,
    verification: "Build package only. Runtime, security, persistence parity, migrations, recovery and deployment remain separate release gates.",
    files };
  writeFileSync(join(directory, MANIFEST), JSON.stringify(manifest, null, 2) + "\n", { flag: "wx" });
  verifyProductionPackage(directory);
  return { directory, manifest: join(directory, MANIFEST), production_ready: false };
}

/** Read-only package integrity check; a modified installation is never silently repaired. */
export function verifyProductionPackage(directory) {
  refuseLinks(directory);
  const path = join(directory, MANIFEST);
  const stat = lstatSync(path);
  if (stat.isSymbolicLink() || !stat.isFile() || stat.size > MAX_MANIFEST_BYTES) throw new Error("Invalid build manifest");
  const manifest = JSON.parse(readFileSync(path, "utf8"));
  if (manifest.schema_version !== 1 || manifest.application !== "phoenix" || manifest.production_ready !== false
      || !/^[a-f0-9]{64}$/.test(manifest.source_fingerprint ?? "") || !Array.isArray(manifest.files)) {
    throw new Error("Invalid build manifest");
  }
  for (const file of manifest.files) {
    if (typeof file.path !== "string" || isAbsolute(file.path) || /[\\:]/.test(file.path)
        || file.path.split("/").some((part) => !part || part === "." || part === "..")) throw new Error("Invalid package file path");
  }
  if (JSON.stringify(manifest.files) !== JSON.stringify(packageFiles(directory, new Set(manifest.files.map((file) => file.path))))) {
    throw new Error("Package bytes do not match the build manifest");
  }
  return manifest;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (process.argv[2] === "--verify" && process.argv.length === 4) {
    const manifest = verifyProductionPackage(resolve(process.argv[3]));
    console.log(JSON.stringify({ package_integrity: "passed", source_commit: manifest.source_commit, production_ready: false }));
  } else {
    const options = parseOptions(process.argv.slice(2));
    const version = (program) => execFileSync(program, ["--version"], { cwd: ROOT, encoding: "utf8", maxBuffer: 64 * 1024 }).trim();
    // PowerShell records the Bun version used to build the frontend.
    const toolVersions = { node: process.version, bun: options.bunVersion,
      cargo: version("cargo"), rustc: version("rustc") };
    console.log(JSON.stringify(packageProduction({ ...options, toolVersions })));
  }
}
