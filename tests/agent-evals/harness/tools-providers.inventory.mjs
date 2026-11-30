// Source-derived inventories for the tools/providers coverage cases.
// This module is read-only: it parses Rust source and returns the names it
// finds. It never executes Rust and never talks to a model or a database.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = path.resolve(HERE, "..", "..", "..");

export function rustFiles(root = path.join(REPO_ROOT, "crates")) {
  const files = [];
  const stack = [root];
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) stack.push(full);
      else if (entry.name.endsWith(".rs")) files.push(full);
    }
  }
  return files.sort();
}

export function relative(file) {
  return path.relative(REPO_ROOT, file).split(path.sep).join("/");
}

function balanced(text, start, open, close) {
  let depth = 0;
  for (let i = start; i < text.length; i += 1) {
    if (text[i] === open) depth += 1;
    else if (text[i] === close) {
      depth -= 1;
      if (depth === 0) return text.slice(start + 1, i);
    }
  }
  throw new Error(`unbalanced ${open}${close} at offset ${start}`);
}

/** Map of Rust `const NAME: &str = "value"` declarations, keyed by NAME. */
export function stringConstants() {
  const map = new Map();
  for (const file of rustFiles()) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(
      /(?:pub\s+)?const\s+([A-Z][A-Z0-9_]*)\s*:\s*&str\s*=\s*"([^"]+)"/g,
    )) {
      if (!map.has(match[1])) map.set(match[1], match[2]);
    }
  }
  return map;
}

/** Tool names behind `builtin_handler!(Struct, [names...], body)` in handlers.rs. */
export function handlerNames() {
  const file = path.join(REPO_ROOT, "crates/plugins/tools/phoenix-tools/src/handlers.rs");
  const text = fs.readFileSync(file, "utf8");
  const constants = stringConstants();
  const found = new Set();
  const marker = "builtin_handler!(";
  let cursor = 0;
  while ((cursor = text.indexOf(marker, cursor)) !== -1) {
    const body = balanced(text, cursor + marker.length - 1, "(", ")");
    const open = body.indexOf("[");
    if (open !== -1) {
      const list = balanced(body, open, "[", "]");
      for (const literal of list.matchAll(/"([a-z][a-z0-9_.]*)"/g)) found.add(literal[1]);
      for (const ident of list.matchAll(/[A-Z][A-Z0-9_]*/g)) {
        const value = constants.get(ident[0]);
        if (value) found.add(value);
      }
    }
    cursor += marker.length;
  }
  return [...found].sort();
}

/** Names advertised by catalog.rs (CORE_TOOLS + EXTENDED_TOOL_INVENTORY). */
export function catalogNames() {
  const file = path.join(REPO_ROOT, "crates/plugins/tools/phoenix-tools/src/catalog.rs");
  const text = fs.readFileSync(file, "utf8");
  const start = text.indexOf("pub const CORE_TOOLS");
  const end = text.indexOf("pub fn is_core");
  const found = new Set();
  for (const match of text.slice(start, end).matchAll(/"([a-z][a-z0-9_<>.]*)"/g)) {
    // Category labels ("agents", "browser", ...) are grouping keys, not tools.
    if (match[1].includes("_") || match[1].includes("<bot>")) found.add(match[1]);
  }
  return [...found].sort();
}

/** Literal first arguments of ToolSpec::new("...") anywhere under crates/. */
export function literalSpecNames() {
  const found = new Set();
  for (const file of rustFiles()) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(/ToolSpec::new\(\s*"([a-z][a-z0-9_.]*)"/g)) {
      found.add(match[1]);
    }
  }
  return [...found].sort();
}

/** Kanban action names from `KanbanAction::X => "kanban_x"` match arms. */
export function kanbanNames() {
  const file = path.join(REPO_ROOT, "crates/plugins/work/phoenix-kanban/src/kanban.rs");
  const text = fs.readFileSync(file, "utf8");
  const found = new Set();
  for (const match of text.matchAll(/KanbanAction::\w+\s*=>\s*"(kanban_[a-z0-9_]+)"/g)) {
    found.add(match[1]);
  }
  return [...found].sort();
}

/** Tool-name constants only (not the many unrelated &str constants in the tree). */
export function toolConstants() {
  const found = new Set();
  for (const [name, value] of stringConstants()) {
    if (!/_TOOL$|_TOOLS$|^TOOL_/.test(name)) continue;
    if (
      /METRIC|COUNTER|HISTOGRAM|TRACE|SPAN|PROVIDER|MODEL|SCOPE|ROOT|KIND|MODE|RESULT|USE|CALL|TOKENS|DENIED|FAILURES|TOTAL/.test(
        name,
      )
    ) {
      continue;
    }
    if (/^[a-z][a-z0-9_]*$/.test(value)) found.add(value);
  }
  return [...found].sort();
}

/** Every tool-like name discovered in step 1 of the coverage task. */
export function toolInventory() {
  return [...new Set([
    ...handlerNames(),
    ...toolConstants(),
    ...catalogNames(),
    ...literalSpecNames(),
    ...kanbanNames(),
  ])]
    .filter((name) => /^[a-z][a-z0-9_]*$/.test(name) || name.includes("<bot>"))
    .sort();
}

/** Provider module identifiers under phoenix-ai-providers/src/providers/mod.rs. */
export function providerModules() {
  const file = path.join(
    REPO_ROOT,
    "crates/plugins/agents/phoenix-ai-providers/src/providers/mod.rs",
  );
  const text = fs.readFileSync(file, "utf8");
  return [...text.matchAll(/\b(?:pub\s+)?mod ([a-z0-9_]+);/g)].map((m) => m[1]).sort();
}

/** Builtin API ids (provider.api()) from the `API_*` constants. */
export function providerApis() {
  const found = new Set();
  for (const file of rustFiles()) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(/pub const (API_[A-Z0-9_]+):\s*&str\s*=\s*"([a-z0-9-]+)"/g)) {
      found.add(match[2]);
    }
  }
  return [...found].sort();
}

/** Wire-format modules under phoenix-provider-formats/src/formats.rs. */
export function formatModules() {
  const file = path.join(REPO_ROOT, "crates/contracts/phoenix-provider-formats/src/formats.rs");
  const text = fs.readFileSync(file, "utf8");
  return [...text.matchAll(/pub mod ([a-z0-9_]+);/g)].map((m) => m[1]).sort();
}

/** Model-provider implementation modules under phoenix-model-providers. */
export function modelProviderModules() {
  const dir = path.join(REPO_ROOT, "crates/plugins/models/phoenix-model-providers/src/providers");
  return fs.readdirSync(dir)
    .filter((name) => name.endsWith(".rs"))
    .map((name) => name.slice(0, -3))
    .sort();
}

/** Every provider/format identifier discovered in step 1 of the coverage task. */
export function providerInventory() {
  return [...new Set([
    ...providerModules().map((name) => `module:${name}`),
    ...providerApis().map((name) => `api:${name}`),
    ...formatModules().map((name) => `format:${name}`),
    ...modelProviderModules().map((name) => `model-provider:${name}`),
  ])].sort();
}
