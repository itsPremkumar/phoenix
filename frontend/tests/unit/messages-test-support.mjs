import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { MESSAGES_MODULES, moduleSource } from "./messages-test-helpers.mjs";

export {
  assertNoForbiddenConstructs,
  assertForbiddenScanDetectsAll,
  forbiddenFindings,
  FORBIDDEN_CONSTRUCT_PROBES,
  stripComments,
} from "./forbidden-constructs.mjs";
export { compile, MESSAGES_MODULES, moduleSource } from "./messages-test-helpers.mjs";

/** Read a file relative to a test module's import.meta.url. */
export function makeReader(metaUrl) {
  return (relative) => readFileSync(new URL(relative, metaUrl), "utf8");
}

/** Return the shared, sorted snapshot of frontend/src/components/messages/. */
export function loadMessagesModules() {
  return { modules: MESSAGES_MODULES, moduleSource };
}

/** Common compiler, reader, and source graph used by Messages contract tests. */
export function createMessagesTestContext(metaUrl) {
  const require = createRequire(metaUrl);
  return {
    ts: require("@typescript/typescript6"),
    read: makeReader(metaUrl),
    modules: MESSAGES_MODULES,
    moduleSource,
  };
}
