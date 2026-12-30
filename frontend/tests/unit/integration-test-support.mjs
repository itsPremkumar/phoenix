import ts from "@typescript/typescript6";
import { commonJsModule } from "../support/test-modules.mjs";
import { lucideReactUrl } from "../support/lucide-entry.mjs";
import { requireStub, rewriteLibImports } from "../support/transitive-import-stubs.mjs";
import { createRenderHarness } from "./_render-harness.mjs";

export function createIntegrationClient(getImpl) {
  const calls = [];
  const integration = commonJsModule("integration", {
    require: requireStub({
      "./http": {
        get: (path) => {
          calls.push({ path, method: "GET" });
          return getImpl(path);
        },
      },
    }),
  });
  return { integration, calls };
}

export function pluginInventoryFixture() {
  return [
    {
      plugin: "phoenix.memory.retrieval",
      state: "Active",
      category: "memory.retrieval",
      dependencies: ["phoenix.memory.core"],
      capabilities: ["memory.retrieval"],
      requested_permissions: ["services.register"],
      granted_permissions: ["services.register"],
      failure_reason: null,
    },
    {
      plugin: "phoenix.broken",
      state: "Failed",
      category: null,
      dependencies: [],
      capabilities: [],
      requested_permissions: [],
      granted_permissions: [],
      failure_reason: "required service was not registered",
    },
  ];
}

export async function createIntegrationRenderGraph(importMetaUrl, patternsSource) {
  const harness = createRenderHarness(importMetaUrl);
  const { read, toDataUrl, transpile, loadUrl, resolveUrl, reactRewrites } = harness;
  const apiUrl = toDataUrl(transpile(read("../../src/lib/api-client.ts")));
  const httpUrl = toDataUrl(
    transpile(read("../../src/lib/http.ts")).replace(/from "\.\/api-client"/g, `from "${apiUrl}"`),
  );
  const integrationUrl = toDataUrl(
    rewriteLibImports(transpile(read("../../src/lib/integration.ts")), { "./http": httpUrl }),
  );
  const uiUrl = toDataUrl(
    reactRewrites(transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })),
  );
  const patternsUrl = toDataUrl(patternsSource);
  const sectionUrl = toDataUrl(
    reactRewrites(
      transpile(read("../../src/components/sections/IntegrationSection.tsx"), {
        jsx: ts.JsxEmit.ReactJSX,
      }),
    )
      .replace(/from "@\/components\/ui"/g, `from "${uiUrl}"`)
      .replace(/from "@\/components\/patterns"/g, `from "${patternsUrl}"`)
      .replace(/from "@\/lib\/integration"/g, `from "${integrationUrl}"`)
      .replace(/from "@\/lib\/http"/g, `from "${httpUrl}"`)
      .replace(/from "lucide-react"/g, `from "${lucideReactUrl}"`),
  );
  return {
    httpUrl,
    loadUrl,
    read,
    resolveUrl,
    section: await loadUrl(sectionUrl),
    loadSection: () => loadUrl(sectionUrl),
    toDataUrl,
    transpile,
  };
}
