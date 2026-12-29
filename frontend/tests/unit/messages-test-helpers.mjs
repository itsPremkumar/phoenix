import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";

export {
  assertNoForbiddenConstructs,
  assertForbiddenScanDetectsAll,
  forbiddenFindings,
  NON_NULL_ASSERTION,
  RAW_PALETTE,
  stripComments,
} from "./forbidden-constructs.mjs";

const requireFromHere = createRequire(import.meta.url);
export const ts = requireFromHere("@typescript/typescript6");

export const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

export const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
export const MESSAGES_MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);

export const moduleSource = (name) => MESSAGES_MODULES.find(([file]) => file === name)?.[1] ?? "";

export const MESSAGES_SECTION = read("../../src/components/sections/MessagesSection.tsx");
export const MESSAGES_VIEW = read("../../src/lib/messages-view.ts");

/**
 * Transpile one TS/TSX module to CommonJS and evaluate it with a require that
 * only resolves the modules it is allowed to depend on. A dependency the module
 * should not have throws, so an accidental import is a test failure rather than
 * a second implementation drifting beside this one.
 */
export function compile(source, dependencies = {}, compilerOptions = {}) {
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
  new Function("require", "module", "exports", compiled)(requireThatResolves, shim, shim.exports);
  return shim.exports;
}
