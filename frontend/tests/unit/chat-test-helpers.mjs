import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

export {
  assertNoForbiddenConstructs,
  forbiddenFindings,
  stripComments,
} from "./forbidden-constructs.mjs";

export const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

/** The `const chatInspector = ( ... );` element in ChatView. */
export function chatInspectorBlock(chat) {
  const start = chat.indexOf("const chatInspector = (");
  assert.notEqual(start, -1, "ChatView must declare the inspector element");
  const end = chat.indexOf("\n  );", start);
  assert.notEqual(end, -1, "the inspector element must be terminated");
  return chat.slice(start, end);
}

/**
 * Transpile a TSX module graph to data: URLs so tests can render real components
 * without a bundler. Package URLs can be overridden for focused test fixtures.
 */
export function createTsxModuleLoader({ packageUrls = {} } = {}) {
  const require = createRequire(import.meta.url);
  const packageUrl = (name) => packageUrls[name] ?? pathToFileURL(require.resolve(name)).href;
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
    const compiled = ts.createSourceFile(
      "test-module.js",
      code,
      ts.ScriptTarget.ES2022,
      true,
      ts.ScriptKind.JS,
    );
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

/**
 * Transpile a TSX module graph to data: URLs with decorative Lucide icons stubbed.
 */
export function createChatTsxLoader({ lucideNames }) {
  const source = `const Icon = () => null;\n${lucideNames.map((name) => `export const ${name} = Icon;`).join("\n")}\n`;
  const lucideStub = `data:text/javascript;base64,${Buffer.from(source).toString("base64")}`;
  return createTsxModuleLoader({ packageUrls: { "lucide-react": lucideStub } });
}
