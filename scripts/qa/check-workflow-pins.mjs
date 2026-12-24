#!/usr/bin/env node
/**
 * Workflow action-pin checker.
 * Fails when a workflow uses a non-local action not pinned to a 40-hex SHA,
 * or when a workflow file is missing a top-level `permissions:` key.
 *
 * Usage:
 *   node scripts/qa/check-workflow-pins.mjs [--dir .github/workflows]
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const SHA_RE = /^[0-9a-f]{40}$/i;

function argValue(name) {
  const index = process.argv.indexOf(name);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

function parseUsesValue(raw) {
  // Remove inline comment (unquoted). A SHA may be followed by " # vX".
  let value = raw.trim();
  // If quoted, extract quoted content.
  if (value.startsWith('"')) {
    const end = value.indexOf('"', 1);
    if (end >= 0) return value.slice(1, end);
  }
  if (value.startsWith("'")) {
    const end = value.indexOf("'", 1);
    if (end >= 0) return value.slice(1, end);
  }
  // Unquoted: strip trailing comment.
  const commentIndex = value.search(/\s+#/);
  if (commentIndex >= 0) value = value.slice(0, commentIndex);
  return value.trim();
}

export function checkWorkflowSource(source, filePath = "<workflow>") {
  const findings = [];
  const lines = source.split(/\r?\n/);
  let hasTopLevelPermissions = false;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNumber = i + 1;

    if (/^permissions\s*:/.test(line)) {
      hasTopLevelPermissions = true;
    }

    // Skip full-line comments.
    if (/^\s*#/.test(line)) continue;

    const usesMatch = line.match(/^(\s*-?\s*uses:\s*)(.+?)\s*$/);
    if (!usesMatch) continue;

    const ref = parseUsesValue(usesMatch[2]);
    if (!ref) continue;

    // Local actions are allowed.
    if (ref.startsWith("./")) continue;

    // Must be pinned to a 40-hex SHA.
    const atIndex = ref.lastIndexOf("@");
    if (atIndex <= 0) {
      findings.push({
        file: filePath,
        line: lineNumber,
        message: `uses: reference is not pinned to a full SHA: ${ref}`,
      });
      continue;
    }

    const version = ref.slice(atIndex + 1);
    if (!SHA_RE.test(version)) {
      findings.push({
        file: filePath,
        line: lineNumber,
        message: `uses: reference is not pinned to a full SHA: ${ref}`,
      });
    }
  }

  if (!hasTopLevelPermissions) {
    findings.unshift({
      file: filePath,
      line: 1,
      message: "workflow is missing top-level permissions: key",
    });
  }

  return findings;
}

export function scanWorkflowFile(filePath) {
  const source = fs.readFileSync(filePath, "utf8");
  return checkWorkflowSource(source, filePath);
}

export function scanWorkflowDir(dirPath) {
  if (!fs.existsSync(dirPath)) return [];
  const entries = fs.readdirSync(dirPath, { withFileTypes: true });
  const files = entries
    .filter((e) => e.isFile() && /\.ya?ml$/i.test(e.name))
    .map((e) => path.join(dirPath, e.name))
    .sort();
  const findings = [];
  for (const file of files) {
    findings.push(...scanWorkflowFile(file));
  }
  return findings;
}

function collectFilesArgs(argv) {
  const files = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === "--files") {
      for (let j = i + 1; j < argv.length && !argv[j].startsWith("--"); j++) {
        files.push(argv[j]);
        i = j;
      }
    }
  }
  return files;
}

export function scanWorkflowFiles(filePaths) {
  const findings = [];
  for (const file of filePaths) {
    findings.push(...scanWorkflowFile(file));
  }
  return findings;
}

export function main(argv = process.argv.slice(2)) {
  const explicitFiles = collectFilesArgs(argv);
  let findings;
  let label;
  if (explicitFiles.length > 0) {
    const files = explicitFiles
      .map((f) => path.resolve(ROOT, f))
      .sort();
    findings = scanWorkflowFiles(files);
    label = `${files.length} workflow file(s)`;
  } else {
    const dir = path.resolve(ROOT, argValue("--dir") ?? ".github/workflows");
    findings = scanWorkflowDir(dir);
    label = dir;
  }
  if (findings.length > 0) {
    console.error(`Workflow pin check failed (${findings.length} finding(s)):`);
    for (const f of findings) {
      console.error(`${f.file}:${f.line}: ${f.message}`);
    }
    return 1;
  }
  console.log(`Workflow pin check passed (${label}).`);
  return 0;
}

const isEntrypoint = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isEntrypoint) {
  try {
    process.exitCode = main();
  } catch (err) {
    console.error(`workflow pin check error: ${err.message}`);
    process.exitCode = 1;
  }
}
