import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/** Shared scaffolding for bot-tools-settings unit tests (compile/load/recording). */

export const compile = (name) =>
  ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

export function loadBotToolsSettings(http = { get: async () => ({}), send: async () => ({}) }) {
  const exports = {};
  new Function("exports", "require", "module", compile("bot-tools-settings"))(
    exports,
    (dependency) => {
      if (dependency === "./http") return http;
      if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`Unexpected dependency: ${dependency}`);
    },
    { exports },
  );
  return exports;
}

export function recording() {
  const calls = [];
  return {
    calls,
    get: async (...args) => {
      calls.push({ kind: "get", args });
      return {};
    },
    send: async (...args) => {
      calls.push({ kind: "send", args });
      return {};
    },
  };
}
