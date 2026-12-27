import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

export const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

/** Comments quote the anti-patterns they explain; scan only real code. */
export function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

/** The `const chatInspector = ( ... );` element in ChatView. */
export function chatInspectorBlock(chat) {
  const start = chat.indexOf("const chatInspector = (");
  assert.notEqual(start, -1, "ChatView must declare the inspector element");
  const end = chat.indexOf("\n  );", start);
  assert.notEqual(end, -1, "the inspector element must be terminated");
  return chat.slice(start, end);
}

const COLOUR_PREFIXES = [
  "bg", "text", "border", "ring", "ring-offset", "divide", "outline", "fill",
  "stroke", "from", "via", "to", "placeholder", "accent", "caret", "decoration",
  "shadow",
];
const COLOUR_FAMILIES = [
  "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber",
  "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
  "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];
const RAW_PALETTE = new RegExp(
  `\\b(?:${COLOUR_PREFIXES.join("|")})-(?:${COLOUR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
    `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
  "g",
);

export function forbiddenFindings(source) {
  const body = stripComments(source);
  const findings = [
    ["raw palette class", [...body.matchAll(RAW_PALETTE)].map((match) => match[0])],
    ["10px type", body.match(/text-\[10px\]/g) ?? []],
    ["window.confirm", body.match(/window\.confirm/g) ?? []],
    ["suppressed check", source.match(/@ts-ignore|@ts-expect-error|eslint-disable/g) ?? []],
    ["any cast", body.match(/\bas\s+any\b|\bas\s+unknown\s+as\b/g) ?? []],
    [
      "non-null assertion",
      [...body.matchAll(/[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/g)].map((match) => match[0]),
    ],
  ];
  return findings
    .filter(([, hits]) => hits.length > 0)
    .map(([label, hits]) => `${label}: ${hits.join(", ")}`);
}

/**
 * Transpile a TSX module graph to data: URLs so tests can render real components
 * without a bundler. Lucide icons resolve to a null stub (decorative only).
 */
export function createChatTsxLoader({ lucideNames }) {
  const require = createRequire(import.meta.url);
  const source = `const Icon = () => null;\n${lucideNames.map((name) => `export const ${name} = Icon;`).join("\n")}\n`;
  const lucideStub = `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;
  const packageUrl = (name) =>
    name === "lucide-react" ? lucideStub : pathToFileURL(require.resolve(name)).href;
  const srcRoot = new URL("../../src/", import.meta.url);
  const moduleUrls = new Map();

  function moduleUrl(file) {
    let target = file;
    if (!/\.(ts|tsx)$/.test(target.pathname)) {
      target = [".ts", ".tsx"]
        .map((extension) => new URL(`${file.href}${extension}`))
        .find((candidate) => existsSync(fileURLToPath(candidate)));
      assert.ok(target, "every local value import must resolve to real source");
    }
    if (moduleUrls.has(target.href)) return moduleUrls.get(target.href);
    let code = ts.transpileModule(readFileSync(target, "utf8"), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: ts.JsxEmit.ReactJSX,
      },
    }).outputText;
    const compiled = ts.createSourceFile("test-module.js", code, ts.ScriptTarget.ES2022, true, ts.ScriptKind.JS);
    const imports = compiled.statements.filter(
      (statement) =>
        ts.isImportDeclaration(statement) ||
        (ts.isExportDeclaration(statement) && statement.moduleSpecifier),
    );
    const rewrites = imports.map((statement) => {
      const name = statement.moduleSpecifier.text;
      const resolved = name.startsWith("@/")
        ? moduleUrl(new URL(name.slice(2), srcRoot))
        : name.startsWith(".")
          ? moduleUrl(new URL(name, target))
          : packageUrl(name);
      return {
        start: statement.moduleSpecifier.getStart(compiled),
        end: statement.moduleSpecifier.getEnd(),
        resolved,
      };
    });
    for (const { start, end, resolved } of rewrites.reverse()) {
      code = `${code.slice(0, start)}${JSON.stringify(resolved)}${code.slice(end)}`;
    }
    const url = `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
    moduleUrls.set(target.href, url);
    return url;
  }

  return { moduleUrl, packageUrl };
}
