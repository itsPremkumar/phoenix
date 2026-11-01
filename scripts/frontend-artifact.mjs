/** Dedicated, immutable Vite verification artifacts. Never adopts production dist/. */
import { createHash } from "node:crypto";
import { existsSync, lstatSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";

const RECEIPT = "artifact.json";
const MAX_FILES = 5000;
const MAX_BYTES = 256 * 1024 * 1024;
const digest = (value) => createHash("sha256").update(value).digest("hex");

export function verificationFrontendDirectory(root, dist) {
  if (typeof dist !== "string" || !/^\.verification\/verify-[a-z0-9-]{1,80}$/.test(dist)) {
    throw new Error("Set PHOENIX_FRONTEND_VERIFY_DIST to a dedicated .verification/verify-<id>");
  }
  const frontend = join(root, "apps/frontend");
  const directory = join(frontend, dist);
  for (const path of [join(root, "apps"), frontend, join(frontend, ".verification"), directory]) {
    if (existsSync(path) && lstatSync(path).isSymbolicLink()) throw new Error("Verification artifacts must not use symbolic links or junctions");
  }
  return directory;
}

export function requireFreshVerificationDirectory(root, dist) {
  const directory = verificationFrontendDirectory(root, dist);
  if (existsSync(directory)) throw new Error("Choose a fresh verification id instead of overwriting an existing artifact");
  return directory;
}

function filesIn(directory) {
  const files = [];
  let total = 0;
  function visit(path) {
    for (const entry of readdirSync(path, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en"))) {
      const target = join(path, entry.name);
      const stat = lstatSync(target);
      if (stat.isSymbolicLink()) throw new Error("Verification artifacts must not use symbolic links or junctions");
      if (stat.isDirectory()) { visit(target); continue; }
      if (!stat.isFile()) throw new Error("Verification artifact contains a non-regular file");
      const file = relative(directory, target).split(sep).join("/");
      if (file === RECEIPT) continue;
      total += stat.size;
      if (stat.size > MAX_BYTES || total > MAX_BYTES || files.length >= MAX_FILES) throw new Error("Verification artifact exceeds its inventory bounds");
      const bytes = readFileSync(target);
      files.push({ path: file, bytes: bytes.length, sha256: digest(bytes) });
    }
  }
  visit(directory);
  if (!files.some((file) => file.path === "index.html") || !files.some((file) => /^assets\/.+\.js$/.test(file.path))) {
    throw new Error("Build the dedicated Vite verification frontend before launching the fixture");
  }
  return files;
}

/** Called only after a successful build; refuses any existing receipt. */
export function recordFrontendArtifact(root, dist, sourceFingerprint) {
  const directory = verificationFrontendDirectory(root, dist);
  if (typeof sourceFingerprint !== "string" || !/^[a-f0-9]{64}$/.test(sourceFingerprint)) throw new Error("Invalid verification source fingerprint");
  const files = filesIn(directory);
  const receipt = { schema_version: 2, builder: "vite", dist,
    buildId: digest(JSON.stringify(files)), source_fingerprint: sourceFingerprint, files };
  writeFileSync(join(directory, RECEIPT), JSON.stringify(receipt, null, 2) + "\n", { flag: "wx" });
  return receipt;
}

/** Read-only validation: every byte must still match the completed build. */
export function verificationFrontendArtifact(root, dist) {
  const directory = verificationFrontendDirectory(root, dist);
  const receiptPath = join(directory, RECEIPT);
  if (!existsSync(receiptPath)) throw new Error("Build the dedicated Vite verification frontend before launching the fixture");
  if (lstatSync(receiptPath).isSymbolicLink() || !lstatSync(receiptPath).isFile() || lstatSync(receiptPath).size > 2 * 1024 * 1024) {
    throw new Error("Invalid verification artifact receipt");
  }
  const receipt = JSON.parse(readFileSync(receiptPath, "utf8"));
  const files = filesIn(directory);
  if (receipt.schema_version !== 2 || receipt.builder !== "vite" || receipt.dist !== dist
      || !/^[a-f0-9]{64}$/.test(receipt.source_fingerprint ?? "")
      || receipt.buildId !== digest(JSON.stringify(files)) || JSON.stringify(receipt.files) !== JSON.stringify(files)) {
    throw new Error("Verification artifact bytes do not match the completed Vite build");
  }
  return { directory, dist, builder: "vite", buildId: receipt.buildId, sourceFingerprint: receipt.source_fingerprint };
}
