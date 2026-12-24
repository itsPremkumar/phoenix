#!/usr/bin/env node
/**
 * Read-only verifier for GitHub required status checks / branch protection.
 *
 * Usage:
 *   node scripts/qa/verify-required-checks.mjs --repo owner/name [--branch main]
 *
 * Exit codes:
 *   0 - required checks match expected list
 *   1 - mismatch (missing/extra required checks)
 *   2 - not verified (missing gh auth, missing permission, or unusable API response)
 */
import { execFileSync } from "node:child_process";
import { pathToFileURL } from "node:url";

// Canonical GitHub Actions status check names (job names as reported by GitHub).
// Keep in sync with docs/security/verification-gates.md.
export const REQUIRED_CHECKS = [
  "Repository safety and type checks",
  "Documentation consistency",
  "Rust, frontend and isolated E2E (ubuntu-latest)",
  "Rust, frontend and isolated E2E (windows-latest)",
  "Rust dependency security audit",
  "Rust formatting checks",
  "Secret leak scan",
  "CodeQL (JavaScript/TypeScript)",
];

export function parseArgs(argv) {
  const args = { repo: null, branch: "main" };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--repo") {
      args.repo = argv[i + 1] ?? null;
      i += 1;
    } else if (arg.startsWith("--repo=")) {
      args.repo = arg.slice("--repo=".length);
    } else if (arg === "--branch") {
      args.branch = argv[i + 1] ?? "main";
      i += 1;
    } else if (arg.startsWith("--branch=")) {
      args.branch = arg.slice("--branch=".length);
    } else if (arg === "--help" || arg === "-h") {
      args.help = true;
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return args;
}

function normalizeName(name) {
  return String(name).trim().replace(/\s+/g, " ");
}

export function extractRequiredChecks(protectionPayload) {
  if (!protectionPayload || typeof protectionPayload !== "object") {
    return null;
  }
  const contexts = protectionPayload?.required_status_checks?.contexts;
  if (Array.isArray(contexts)) {
    return contexts.map(normalizeName).filter(Boolean);
  }
  const checks = protectionPayload?.required_status_checks?.checks;
  if (Array.isArray(checks)) {
    return checks
      .map((entry) => (entry && typeof entry === "object" ? entry.context : null))
      .filter((name) => typeof name === "string")
      .map(normalizeName)
      .filter(Boolean);
  }
  return null;
}

export function compareChecks(expected, actual) {
  const expectedSet = new Set(expected.map(normalizeName));
  const actualSet = new Set(actual.map(normalizeName));
  const missing = [...expectedSet].filter((name) => !actualSet.has(name)).sort();
  const extra = [...actualSet].filter((name) => !expectedSet.has(name)).sort();
  return { missing, extra, ok: missing.length === 0 && extra.length === 0 };
}

function printNotVerified(message) {
  console.error(`NOT VERIFIED: ${message}`);
}

function runGh(args) {
  return execFileSync("gh", args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

export function fetchBranchProtection(repo, branch) {
  const output = runGh(["api", `repos/${repo}/branches/${branch}/protection`]);
  return JSON.parse(output);
}

function classifyGhError(error) {
  const text = `${error?.stderr ?? ""}\n${error?.stdout ?? ""}\n${error?.message ?? ""}`;
  if (/gh: not found|not recognized|ENOENT/i.test(text)) {
    return "gh CLI is not installed";
  }
  if (/auth login|not logged|authentication|HTTP 401|HTTP 403|Resource not accessible/i.test(text)) {
    return "gh authentication or admin permission is unavailable";
  }
  if (/HTTP 404|Branch not protected/i.test(text)) {
    return "branch protection is not configured or not visible";
  }
  return `gh api call failed: ${text.trim().split(/\r?\n/)[0]}`;
}

export function main(argv = process.argv.slice(2)) {
  let args;
  try {
    args = parseArgs(argv);
  } catch (error) {
    console.error(`ERROR: ${error.message}`);
    return 2;
  }
  if (args.help) {
    console.log("Usage: node scripts/qa/verify-required-checks.mjs --repo owner/name [--branch main]");
    return 0;
  }
  if (!args.repo || !/^[^/\s]+\/[^/\s]+$/.test(args.repo)) {
    console.error("ERROR: --repo owner/name is required");
    return 2;
  }

  let protection;
  try {
    protection = fetchBranchProtection(args.repo, args.branch);
  } catch (error) {
    printNotVerified(classifyGhError(error));
    return 2;
  }

  const actual = extractRequiredChecks(protection);
  if (!actual) {
    printNotVerified("branch protection response did not contain required_status_checks");
    return 2;
  }

  const result = compareChecks(REQUIRED_CHECKS, actual);
  if (result.ok) {
    console.log(`OK: required checks match (${REQUIRED_CHECKS.length}) for ${args.repo}@${args.branch}`);
    return 0;
  }

  console.error(`MISMATCH: required checks differ for ${args.repo}@${args.branch}`);
  if (result.missing.length > 0) {
    console.error("Missing required checks:");
    for (const name of result.missing) console.error(`- ${name}`);
  }
  if (result.extra.length > 0) {
    console.error("Unexpected required checks:");
    for (const name of result.extra) console.error(`- ${name}`);
  }
  return 1;
}

const isEntrypoint = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (isEntrypoint) {
  process.exitCode = main();
}
