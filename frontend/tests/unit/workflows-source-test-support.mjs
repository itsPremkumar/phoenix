import { readFileSync } from "node:fs";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

/** Read the workflow panel and one source pinned by a focused workflow suite. */
export function readWorkflowSources(baseUrl, detailPath) {
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  return {
    detail: read(detailPath),
    section: read("../../src/components/sections/WorkflowsSection.tsx"),
  };
}

/** Load the workflow client with its controllable HTTP boundary. */
export async function loadWorkflowClient() {
  const stubUrl = controllableHttpStubUrl();
  const workflow = await import(moduleUrl("workflows", { stubs: { "./http": stubUrl } }));
  const { setHttpHandler } = await import(stubUrl);
  return { setHttpHandler, workflow };
}
