import { instantiateCommonJsFile } from "../support/transitive-import-stubs.mjs";

/** Shared scaffolding for bot-tools-settings unit tests (compile/load/recording). */

export function loadBotToolsSettings(http = { get: async () => ({}), send: async () => ({}) }) {
  return instantiateCommonJsFile("../../src/lib/bot-tools-settings.ts", import.meta.url, {
    "./http": http,
  });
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
