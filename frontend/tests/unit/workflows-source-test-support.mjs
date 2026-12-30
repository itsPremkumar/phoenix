import { readFileSync } from "node:fs";

/** Read the workflow panel and one source pinned by a focused workflow suite. */
export function readWorkflowSources(baseUrl, detailPath) {
  const read = (relative) => readFileSync(new URL(relative, baseUrl), "utf8");
  return {
    detail: read(detailPath),
    section: read("../../src/components/sections/WorkflowsSection.tsx"),
  };
}
