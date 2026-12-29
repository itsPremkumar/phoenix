import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

/** Read the source files shared by the workspace-view contract suites. */
export function loadWorkspaceViewTestSources(baseUrl) {
  const read = (relativePath) => readFileSync(new URL(relativePath, baseUrl), "utf8");
  const viewIds = read("../../src/lib/workspace-view.ts");

  return {
    chatView: read("../../src/components/chat/WorkspaceSections.tsx"),
    navTabs: read("../../src/components/NavTabs.tsx"),
    read,
    sectionLoaders: read("../../src/lib/workspace-registry.ts"),
    viewIds,
  };
}

/** Read the metadata entries from the canonical WorkspaceView registry source. */
export function parseWorkspaceViewRegistry(viewSource) {
  const registryStart = viewSource.indexOf("export const VIEW_REGISTRY");
  const registryEnd = viewSource.indexOf("] as const", registryStart);
  const registryBlock = viewSource.slice(registryStart, registryEnd);
  const registryEntries = [
    ...registryBlock.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g),
  ].map((match) => ({ id: match[1], chunk: match[2] }));
  const registryIds = registryEntries.map((entry) => entry.id);
  const entryChunk = (id) => registryEntries.find((entry) => entry.id === id)?.chunk ?? "";
  const tabOrderOf = (id) => Number(entryChunk(id).match(/tabOrder: (\d+)/)?.[1]);

  return { entryChunk, registryBlock, registryEntries, registryIds, tabOrderOf };
}

/** Assert the shared PageHeader and PageTabs wiring on a workspace section. */
export function assertWorkspaceSectionPagePatterns(sectionSource, title) {
  assert.match(
    sectionSource,
    /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/,
  );
  assert.match(sectionSource, /import\s*\{[^}]*PageTabs[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(sectionSource, new RegExp(`<PageHeader\\b[\\s\\S]*?title="${title}"`));
  assert.match(sectionSource, new RegExp(`<PageTabs\\b[\\s\\S]*?aria-label="${title} domains"`));
}
