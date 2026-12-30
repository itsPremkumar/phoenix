import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import {
  installFetchTransport,
  requireStub,
  restoreFetchTransport,
} from "./transitive-import-stubs.mjs";

const transpile = (name) =>
  ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

function load(source, dependencies = {}) {
  const exports = {};
  new Function("exports", "require", "process", "console", "fetch", source)(
    exports,
    requireStub(dependencies),
    { env: {} },
    console,
    () => {
      throw new Error("Raw fetch must not be used");
    },
  );
  return exports;
}

/** Exercise a lib client through the real HTTP and fetch transport boundary. */
export function createGatewayClientHarness(moduleName) {
  const sources = {
    "api-client": transpile("api-client"),
    http: transpile("http"),
    client: transpile(moduleName),
  };
  const apiClient = load(sources["api-client"]);

  function fixture(respond) {
    const calls = [];
    installFetchTransport(async (url, init) => {
      calls.push({ url, ...init });
      return respond(url, init);
    });
    const http = load(sources.http, { "./api-client": apiClient });
    return { calls, client: load(sources.client, { "./http": http }) };
  }

  return { fixture };
}

/** Failure response that proves clients reject before attempting to parse a body. */
export function gatewayFailureResponse(status) {
  return {
    ok: false,
    status,
    json() {
      throw new Error("error body must not be read");
    },
  };
}

export { restoreFetchTransport };
