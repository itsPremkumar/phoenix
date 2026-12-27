import { readdirSync, readFileSync } from "node:fs";

/** Read a file relative to a test module's import.meta.url. */
export function makeReader(metaUrl) {
  return (relative) => readFileSync(new URL(relative, metaUrl), "utf8");
}

/** Load every .ts/.tsx module in frontend/src/components/messages/ once. */
export function loadMessagesModules(metaUrl) {
  const dir = new URL("../../src/components/messages/", metaUrl);
  const modules = readdirSync(dir)
    .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
    .sort()
    .map((file) => [file, readFileSync(new URL(file, dir), "utf8")]);
  const moduleSource = (name) => modules.find(([file]) => file === name)?.[1] ?? "";
  return { modules, moduleSource };
}

/** Blank out comments before class-name and banned-construct scanning. */
export function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/**
 * A postfix non-null assertion: `bot!`, `rows![0]`, `value!;`, `value!()`.
 * The prefix logical NOT (`!bot`) and inequality (`!==`) do not match.
 */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/;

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

/** Probes that must each be detected by forbiddenFindings (and a clean control). */
export const FORBIDDEN_CONSTRUCT_PROBES = {
  "raw palette class": '<div className="bg-rose-500" />',
  "10px type": '<span className="text-[10px]" />',
  "window.confirm": 'window.confirm("go?")',
  "suppressed check": "// @ts-ignore\nconst value = 1;",
  "any cast": "const value = payload as any;",
  "non-null assertion": "const name = bot!.name; const run = value!();",
};
