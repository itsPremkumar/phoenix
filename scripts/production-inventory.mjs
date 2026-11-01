/** Read-only source inventory. Declarations and metadata are not runtime/release evidence. */
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, existsSync, fstatSync, openSync, readFileSync, readSync, readdirSync, statSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { inventory as storageInventory, maskRust } from "./surrealdb-audit.mjs";

export const ROOT = dirname(dirname(fileURLToPath(import.meta.url)));
const MAX_SOURCE_BYTES = 2 * 1024 * 1024;
const EXCLUDED_DIRECTORIES = new Set([".git", ".next", ".phoenix", ".verification", "dist", "node_modules", "target"]);
const HTTP_METHODS = new Set(["get", "post", "put", "patch", "delete", "head", "options"]);

function portable(root, path) {
  return relative(root, path).split(sep).join("/");
}

function inside(root, path) {
  const value = relative(root, path);
  return value === "" || (!isAbsolute(value) && !value.startsWith(`..${sep}`) && value !== "..");
}

function files(root, directory, skipped) {
  if (!existsSync(directory)) return [];
  const result = [];
  for (const entry of readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en"))) {
    const path = join(directory, entry.name);
    if (entry.isSymbolicLink()) {
      skipped.push({ path: portable(root, path), reason: "symbolic link: not followed" });
    } else if (entry.isDirectory() && !EXCLUDED_DIRECTORIES.has(entry.name)) {
      result.push(...files(root, path, skipped));
    } else if (entry.isFile()) {
      result.push(path);
    }
  }
  return result;
}

function boundedRead(root, path, skipped, maximum) {
  if (statSync(path).size > maximum) {
    skipped.push({ path: portable(root, path), reason: `source exceeds ${maximum} bytes` });
    return null;
  }
  return readFileSync(path, "utf8");
}

function lineAt(text, index) {
  return text.slice(0, index).split("\n").length;
}

function fileDigest(path) {
  const file = openSync(path, "r");
  try {
    const before = fstatSync(file);
    const hash = createHash("sha256");
    const buffer = Buffer.alloc(64 * 1024);
    let bytes = 0;
    for (;;) {
      const count = readSync(file, buffer, 0, buffer.length, null);
      if (count === 0) break;
      hash.update(buffer.subarray(0, count));
      bytes += count;
    }
    const after = fstatSync(file);
    const current = statSync(path);
    if (bytes !== before.size || after.size !== before.size || before.mtimeMs !== after.mtimeMs
        || current.ino !== before.ino || current.mtimeMs !== before.mtimeMs) {
      throw new Error("A verification input changed while it was being fingerprinted");
    }
    return hash.digest("hex");
  } finally {
    closeSync(file);
  }
}

function argumentEnd(mask, start) {
  let depth = 1;
  for (let index = start + 1; index < mask.length; index++) {
    if (mask[index] === "(") depth++;
    if (mask[index] === ")" && --depth === 0) return index;
  }
  return null;
}

/** Only literal declarations are collected; no AST/build/runtime availability is inferred. */
export function sourceDeclarations(text) {
  const mask = maskRust(text);
  const plugins = [];
  const routes = [];
  const interfaces = [];
  const declarations = [
    ["constant", /\bconst\s+(?:ID|PLUGIN_ID)\s*:\s*&(?:'static\s+)?str\s*=/g],
    ["manifest", /\b(?:PluginManifest|SharedServicePlugin)\s*::\s*new\s*\(/g],
  ];
  for (const [kind, expression] of declarations) {
    for (const match of mask.matchAll(expression)) {
      const literal = /^\s*"(phoenix\.[a-z0-9_]+(?:[.\-][a-z0-9_]+)*)"/.exec(text.slice(match.index + match[0].length));
      if (literal) plugins.push({ id: literal[1], line: lineAt(text, match.index), declaration: kind });
    }
  }
  for (const match of mask.matchAll(/\.route\s*\(/g)) {
    const literal = /^\s*("(?:[^"\\]|\\.)*")/.exec(text.slice(match.index + match[0].length));
    if (!literal) continue;
    let path;
    try { path = JSON.parse(literal[1]); } catch { continue; }
    if (!path.startsWith("/")) continue;
    const end = argumentEnd(mask, match.index + match[0].length - 1);
    const methods = end === null ? [] : [...new Set([...mask.slice(match.index, end).matchAll(/\b([a-z]+)\s*\(/g)]
      .map((method) => method[1]).filter((method) => HTTP_METHODS.has(method)))].sort();
    routes.push({ path, methods, line: lineAt(text, match.index), verification: "literal source candidate" });
  }
  for (const match of mask.matchAll(/\bpub\s+trait\s+([A-Za-z_]\w*)/g)) {
    interfaces.push({ name: match[1], line: lineAt(text, match.index) });
  }
  const tests = [...mask.matchAll(/#\[\s*(?:[A-Za-z_]\w*::)?test(?:\([^\]]*\))?\s*\]/g)].length;
  return { plugins, routes, interfaces, test_declarations: tests };
}

function classification(name, workspace, path) {
  if (path.includes("/vendor/")) return "vendored library";
  if (!workspace) return "outside workspace: review required";
  if (name === "phoenix-storage-surrealdb") return "primary persistence";
  if (["phoenix-plugin-sdk", "phoenix-plugins", "phoenix-core-plugin-common"].includes(name)) return "plugin contracts/host";
  if (["phoenix-core", "phoenix-identity", "phoenix-trust", "phoenix-security", "phoenix-secrets", "phoenix-contracts"].includes(name)) return "foundations/mandatory guards";
  if (["phoenix-config", "phoenix-cli", "phoenix-api", "phoenix-gateway"].includes(name)) return "configuration/composition/transport";
  if (/^phoenix-(?:agent|brain|model|provider|context|message|sdk|rig)/.test(name)) return "agent/model capability or support";
  if (/^phoenix-(?:memory|cognition|letta|graphrag|codegraph|rag|epistemic|decisions)/.test(name)) return "memory/knowledge capability or support";
  if (/^phoenix-(?:swarm|subagent|orchestrator|scheduler|cron|workflow|recipe|automation|durable|harness|evolution|learning|research|eval|checkpoint)/.test(name)) return "execution/orchestration capability or support";
  if (/^phoenix-(?:tool|mcp|acp|a2a|channel|hook|skill|browser|web|office|document|voice|python|environment|sandbox|exec|unified-exec|apply-patch|extension|plugin)/.test(name)) return "tools/integrations capability or support";
  if (/^phoenix-(?:tui|terminal|ansi|notify|palette|localization|vitals|observability|diagnostics|supervisor)/.test(name)) return "UI/operations capability or support";
  return "support library: review required";
}

export function collectInventory({ root = ROOT, metadata, sourceState = null, storage = null, maximumSourceBytes = MAX_SOURCE_BYTES } = {}) {
  if (!metadata || !Array.isArray(metadata.packages) || !Array.isArray(metadata.workspace_members)) {
    throw new Error("Validated Cargo metadata is required; workspace membership cannot be guessed from folders");
  }
  root = resolve(root);
  const skipped = [];
  const crateFiles = files(root, join(root, "crates"), skipped);
  const toolFiles = files(root, join(root, "tools"), skipped);
  const frontendFiles = files(root, join(root, "apps/frontend"), skipped);
  const scriptFiles = files(root, join(root, "scripts"), skipped);
  const workspace = new Set(metadata.workspace_members);
  const packages = new Map();
  for (const item of metadata.packages) {
    const manifest = resolve(item.manifest_path);
    const inRoot = inside(root, manifest);
    const path = inRoot ? portable(root, manifest) : "[outside repository]";
    packages.set(manifest, {
      name: item.name,
      manifest: path,
      workspace: workspace.has(item.id),
      classification: classification(item.name, workspace.has(item.id), path),
      source_files: 0,
      test_declarations: 0,
      test_files: [],
      plugin_candidates: 0,
      public_interface_candidates: 0,
      runtime_verified: false,
      coverage: inRoot ? "source inspection only" : "external source not read",
      directory: dirname(manifest),
    });
  }
  for (const manifest of [...crateFiles, ...toolFiles].filter((path) => path.endsWith(`${sep}Cargo.toml`))) {
    if (packages.has(manifest)) continue;
    const text = boundedRead(root, manifest, skipped, maximumSourceBytes);
    if (text === null) continue;
    const section = /\[package\]([\s\S]*?)(?=\n\s*\[|$)/.exec(text)?.[1];
    if (!section) continue;
    const name = /^\s*name\s*=\s*"([^"]+)"/m.exec(section)?.[1];
    if (!name) {
      skipped.push({ path: portable(root, manifest), reason: "package name cannot be resolved statically" });
      continue;
    }
    const path = portable(root, manifest);
    packages.set(manifest, {
      name, manifest: path, workspace: false, classification: classification(name, false, path),
      source_files: 0, test_declarations: 0, test_files: [], plugin_candidates: 0,
      public_interface_candidates: 0, runtime_verified: false, coverage: "source inspection only",
      directory: dirname(manifest),
    });
  }
  const owners = [...packages.values()].filter((item) => item.manifest !== "[outside repository]")
    .sort((a, b) => b.directory.length - a.directory.length);
  const plugins = [];
  const routes = [];
  const interfaces = [];
  const hashes = [];
  for (const path of [...crateFiles, ...toolFiles].filter((file) => file.endsWith(".rs"))) {
    const owner = owners.find((item) => inside(item.directory, path));
    const text = boundedRead(root, path, skipped, maximumSourceBytes);
    if (text === null) continue;
    const file = portable(root, path);
    hashes.push(`${file}\0${createHash("sha256").update(text).digest("hex")}`);
    const declarations = sourceDeclarations(text);
    const origin = { file, package: owner?.name ?? null, workspace: owner?.workspace ?? false };
    if (owner) {
      owner.source_files++;
      owner.test_declarations += declarations.test_declarations;
      if (declarations.test_declarations) owner.test_files.push(file);
      owner.plugin_candidates += declarations.plugins.length;
      owner.public_interface_candidates += declarations.interfaces.length;
    }
    plugins.push(...declarations.plugins.map((item) => ({ ...origin, ...item, runtime_verified: false })));
    routes.push(...declarations.routes.map((item) => ({ ...origin, ...item })));
    interfaces.push(...declarations.interfaces.map((item) => ({ ...origin, ...item })));
  }
  const packagePath = join(root, "apps/frontend/package.json");
  const frontendPackage = existsSync(packagePath) ? JSON.parse(readFileSync(packagePath, "utf8")) : null;
  const defaultGlobKnown = typeof frontendPackage?.scripts?.test === "string"
    && /(?:^|\s)src\/lib\/\*\.test\.mjs(?:\s|$)/.test(frontendPackage.scripts.test);
  const frontendTests = frontendFiles.filter((file) => file.endsWith(".test.mjs")).map((path) => {
    const file = portable(join(root, "apps/frontend"), path);
    return { file, in_default_test_glob: defaultGlobKnown ? /^src\/lib\/[^/]+\.test\.mjs$/.test(file) : null };
  }).sort((a, b) => a.file.localeCompare(b.file, "en"));
  const manifests = [...packages.values()].map(({ directory, ...item }) => ({ ...item, test_files: item.test_files.sort() }))
    .sort((a, b) => a.manifest.localeCompare(b.manifest, "en") || a.name.localeCompare(b.name, "en"));
  const otherInputs = [...crateFiles, ...toolFiles, ...frontendFiles, ...scriptFiles]
    .filter((path) => /(?:Cargo\.(?:toml|lock)|(?:^|[\\/])LICENSE(?:\.[^\\/]+)?|\.(?:rs|[cm]?[jt]sx?|json|css|ps1|toml|ya?ml|md|txt|html|sql|surql|csv|py|sh|svg|ttf|woff2?|png|jpe?g|example))$/.test(path));
  const inputHashes = [];
  for (const path of [join(root, "Cargo.toml"), join(root, "Cargo.lock"), join(root, "rust-toolchain.toml"),
    join(root, "rust-toolchain"), join(root, ".cargo/config.toml"), join(root, ".cargo/config"), ...otherInputs]) {
    if (!existsSync(path)) continue;
    inputHashes.push(`${portable(root, path)}\0${fileDigest(path)}`);
  }
  const order = (a, b) => a.file.localeCompare(b.file, "en") || a.line - b.line;
  return {
    schema_version: 1,
    verification: "Read-only static candidates. Includes test/reference source. No compilation, activation, live API, database, or browser operation is performed.",
    source_state: sourceState,
    rust_source_fingerprint: createHash("sha256").update(hashes.sort().join("\n")).digest("hex"),
    verification_input_fingerprint: createHash("sha256").update([...new Set(inputHashes)].sort().join("\n")).digest("hex"),
    summary: {
      workspace_packages: metadata.workspace_members.length,
      source_packages: manifests.length,
      outside_workspace_packages: manifests.filter((item) => !item.workspace).length,
      rust_files_inspected: hashes.length,
      rust_test_declaration_candidates: manifests.reduce((sum, item) => sum + item.test_declarations, 0),
      plugin_declaration_candidates: plugins.length,
      literal_route_candidates: routes.length,
      public_interface_candidates: interfaces.length,
      frontend_test_files: frontendTests.length,
      frontend_tests_outside_default_glob: defaultGlobKnown ? frontendTests.filter((item) => !item.in_default_test_glob).length : null,
      skipped_paths: skipped.length,
      production_ready: false,
    },
    storage_audit: storage,
    packages: manifests,
    plugin_candidates: plugins.sort(order),
    route_candidates: routes.sort(order),
    interface_candidates: interfaces.sort(order),
    frontend: {
      scripts: frontendPackage?.scripts ?? null,
      tests: frontendTests,
      e2e_configs: frontendFiles.filter((file) => /(?:^|[\\/])playwright\.config\.[cm]?[jt]s$/.test(file)).map((file) => portable(root, file)),
      root_ci_workflows_present: existsSync(join(root, ".github/workflows")),
    },
    skipped_paths: skipped.sort((a, b) => a.path.localeCompare(b.path, "en")),
    unverified_release_gates: ["runtime bindings and required-plugin readiness", "reference-based persistence parity",
      "all intended/excluded package builds", "host-enforced API namespaces and ownership", "browser-to-database E2E",
      "populated schema upgrades and interruption recovery", "live backup/restore and production deployment"],
  };
}

function cell(value) {
  return String(value ?? "unknown").replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;")
    .replaceAll("|", "\\|").replaceAll("`", "\\`").replaceAll("\n", " ");
}

export function renderMarkdown(report) {
  const lines = ["# Phoenix production baseline: source inventory", "", `Commit: ${cell(report.source_state?.head)}`, "",
    "**Not production-ready.** This is a read-only source inventory, not proof of build, runtime activation, correct persistence, or end-to-end behavior.", "",
    "Source declaration counts include tests/reference code and cannot be treated as feature or active-plugin counts.", "",
    "## Summary", "", ...Object.entries(report.summary).map(([name, value]) => `- ${cell(name)}: ${cell(value)}`), "",
    "## Package/capability ownership matrix", "",
    "Classification is a navigation/review aid, not proof that a package is one plugin. Every runtime binding remains unverified.", "",
    "| Source owner | Classification | Workspace | Rust files | Test candidates | Plugin candidates | Manifest |",
    "|---|---|---|---:|---:|---:|---|",
    ...report.packages.map((item) => `| ${cell(item.name)} | ${cell(item.classification)} | ${item.workspace ? "yes" : "no"} | ${item.source_files} | ${item.test_declarations} | ${item.plugin_candidates} | ${cell(item.manifest)} |`),
    "", "## Plugin declarations — runtime state unverified", "", "| ID candidate | Source owner | Evidence |", "|---|---|---|",
    ...report.plugin_candidates.map((item) => `| ${cell(item.id)} | ${cell(item.package)} | ${cell(item.file)}:${item.line} |`),
    "", "## Literal API/transport routes — mounting and auth unverified", "",
    "Dynamic routes, nest prefixes, generated routes, and compiled feature selection require separate verification.", "",
    "| Path candidate | Method candidates | Source owner | Evidence |", "|---|---|---|---|",
    ...report.route_candidates.map((item) => `| ${cell(item.path)} | ${cell(item.methods.join(", ") || "unknown")} | ${cell(item.package)} | ${cell(item.file)}:${item.line} |`),
    "", "## Public interface candidates", "", "| Contract candidate | Source owner | Evidence |", "|---|---|---|",
    ...report.interface_candidates.map((item) => `| ${cell(item.name)} | ${cell(item.package)} | ${cell(item.file)}:${item.line} |`),
    "", "## Frontend test discovery", "", "| Suite | In current default glob |", "|---|---|",
    ...report.frontend.tests.map((item) => `| ${cell(item.file)} | ${item.in_default_test_glob === null ? "unknown" : item.in_default_test_glob ? "yes" : "no — run explicitly"} |`),
    "", "## Storage audit — static candidates only", "",
    report.storage_audit ? `\`\`\`json\n${JSON.stringify(report.storage_audit, null, 2)}\n\`\`\`` : "Not measured in this inventory.",
    "", "## Inspection limitations / skipped paths", "",
    ...(report.skipped_paths.length ? report.skipped_paths.map((item) => `- ${cell(item.path)}: ${cell(item.reason)}`) : ["No path was skipped by the bounded source scan."]),
    "", "## Unverified release gates", "", ...report.unverified_release_gates.map((gate) => `- [ ] ${cell(gate)}`), ""];
  return lines.join("\n");
}

export function inspectRepository(root = ROOT) {
  const metadata = JSON.parse(execFileSync("cargo", ["metadata", "--no-deps", "--locked", "--offline", "--format-version", "1"], {
    cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024,
  }));
  const head = execFileSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).trim();
  const status = execFileSync("git", ["status", "--porcelain=v1", "--untracked-files=all"], { cwd: root, encoding: "utf8", maxBuffer: 1024 * 1024 });
  return collectInventory({ root, metadata, sourceState: { head, dirty_paths: status.split(/\r?\n/).filter(Boolean) }, storage: storageInventory().summary });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = new Set(process.argv.slice(2));
  for (const arg of args) if (!["--summary", "--markdown"].includes(arg)) throw new Error(`Unknown option ${arg}`);
  if (args.has("--summary") && args.has("--markdown")) throw new Error("Choose --summary or --markdown, not both");
  const report = inspectRepository();
  console.log(args.has("--markdown") ? renderMarkdown(report) : JSON.stringify(args.has("--summary") ? report.summary : report, null, 2));
}
