import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);

export const resolvePackageUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
export const jsxRuntimeUrls = {
  react: resolvePackageUrl("react"),
  "react/jsx-runtime": resolvePackageUrl("react/jsx-runtime"),
};

/** Transpile source modules into real temporary files so Node resolves imports normally. */
export function makeTranspiledModuleHarness(baseUrl, outName) {
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  const outputDirectory = join(tmpdir(), `${outName}-${process.pid}`);
  mkdirSync(outputDirectory, { recursive: true });

  function compile(relative, { jsx = false, specifiers = {} } = {}) {
    let code = ts.transpileModule(read(relative), {
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
        jsx: jsx ? ts.JsxEmit.ReactJSX : undefined,
      },
    }).outputText;
    for (const [from, to] of Object.entries(specifiers)) {
      code = code.replace(
        new RegExp(`(from\\s+)"${from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`, "g"),
        `$1"${to}"`,
      );
    }
    return code;
  }

  function emit(name, code) {
    const filePath = join(outputDirectory, `${name}.mjs`);
    writeFileSync(filePath, code, "utf8");
    return pathToFileURL(filePath).href;
  }

  const loadFile = (name) => import(pathToFileURL(join(outputDirectory, `${name}.mjs`)).href);

  return { read, compile, emit, loadFile };
}
