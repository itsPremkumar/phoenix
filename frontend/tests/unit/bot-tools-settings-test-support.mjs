import { readFileSync } from "node:fs";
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

/** Read the shared client, panel and settings helpers pinned by these suites. */
export function readBotToolsSettingsSources(baseUrl, panelName) {
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  return {
    client: read("../../src/lib/bot-tools-settings.ts"),
    panel: read(`../../src/components/bots/settings/${panelName}`),
    shared: read("../../src/components/bots/settings/settings-panel-shared.tsx"),
  };
}
