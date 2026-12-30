import { readFileSync } from "node:fs";
import { commonJsModule } from "../support/test-modules.mjs";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/** Load source and the real bot-detail module with stable read-only dependencies. */
export function createBotDetailTestSupport(importMetaUrl, { workRunsFor = () => [] } = {}) {
  const read = (relative) => {
    try {
      return readFileSync(new URL(relative, importMetaUrl), "utf8");
    } catch {
      return "";
    }
  };
  const botDetail = commonJsModule("bot-detail", {
    require: {
      "./api-envelope": stubModuleExports("./api-envelope"),
      "./api-client": { apiFetch: async () => ({ json: async () => ({}) }) },
      "./bots": { normalizeBot: (raw) => raw },
      "./bot-working-status": {
        fetchPauseState: async () => ({ ok: true, value: {} }),
        normalizeWorkReport: (raw) => raw,
        normalizeHealthOverview: (raw) => raw,
        workRunsFor,
      },
      "./kanban": { listKanbanTasks: async () => [] },
      "./bot-capabilities": { normalizeCapabilityScope: (raw) => raw },
      "./bot-routines": { normalizeBotRoutines: (raw) => raw },
    },
    globals: { process: { env: {} }, console: { error: () => {} } },
  });
  return { botDetail, read };
}
