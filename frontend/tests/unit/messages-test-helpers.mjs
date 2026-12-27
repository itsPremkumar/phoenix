import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";

const requireFromHere = createRequire(import.meta.url);
export const ts = requireFromHere("@typescript/typescript6");

export const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

export const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
export const MESSAGES_MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);

export const moduleSource = (name) =>
  MESSAGES_MODULES.find(([file]) => file === name)?.[1] ?? "";

export const MESSAGES_SECTION = read("../../src/components/sections/MessagesSection.tsx");
export const MESSAGES_VIEW = read("../../src/lib/messages-view.ts");

/**
 * Transpile one TS/TSX module to CommonJS and evaluate it with a require that
 * only resolves the modules it is allowed to depend on. A dependency the module
 * should not have throws, so an accidental import is a test failure rather than
 * a second implementation drifting beside this one.
 */
export function compile(source, dependencies, compilerOptions = {}) {
  const compiled = ts.transpileModule(source, {
    compilerOptions: {
      module: ts.ModuleKind.CommonJS,
      target: ts.ScriptTarget.ES2022,
      ...compilerOptions,
    },
  }).outputText;
  const shim = { exports: {} };
  const requireThatResolves = (name) => {
    const dependency = dependencies[name];
    if (dependency) return dependency;
    throw new Error(`${name} must not be imported by this module`);
  };
  new Function("require", "module", "exports", compiled)(
    requireThatResolves,
    shim,
    shim.exports,
  );
  return shim.exports;
}

/** Blank out comments before class-name and banned-construct scanning. */
export function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
export const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`, `value!()`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
export const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

/**
 * Every banned construct in `source`, by label.
 *
 * Suppressions only take effect inside comments, so that probe reads the RAW
 * source; the class-name and cast checks read the comment-stripped body
 * because a comment may legitimately name the thing it forbids.
 */
export function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", RAW_PALETTE.test(body)],
    ["10px type", /text-\[10px\]/.test(body)],
    ["window.confirm", /window\.confirm/.test(body)],
    ["suppressed check", /@ts-ignore|@ts-expect-error|eslint-disable/.test(source)],
    ["any cast", /\bas\s+any\b|\bas\s+unknown\s+as\b/.test(body)],
    ["non-null assertion", NON_NULL_ASSERTION.test(body)],
  ];
  return findings.filter(([, hit]) => hit).map(([label]) => label);
}
