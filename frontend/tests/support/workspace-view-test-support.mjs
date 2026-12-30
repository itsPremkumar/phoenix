import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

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
  assert.notEqual(registryStart, -1, "workspace-view.ts must export VIEW_REGISTRY");
  const registryEnd = viewSource.indexOf("] as const", registryStart);
  assert.notEqual(registryEnd, -1, "VIEW_REGISTRY must be an as-const array");
  const registryBlock = viewSource.slice(registryStart, registryEnd);
  const registryEntries = [
    ...registryBlock.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g),
  ].map((match) => ({ id: match[1], chunk: match[2] }));
  const registryIds = registryEntries.map((entry) => entry.id);
  const entryChunk = (id) => registryEntries.find((entry) => entry.id === id)?.chunk ?? "";
  const tabOrderOf = (id) => Number(entryChunk(id).match(/tabOrder: (\d+)/)?.[1]);

  return { entryChunk, registryBlock, registryEntries, registryIds, tabOrderOf };
}

/** Load one section and its canonical registry context for section contract suites. */
export function loadWorkspaceSectionTestContext(baseUrl, sectionPath) {
  const sources = loadWorkspaceViewTestSources(baseUrl);
  return {
    ...sources,
    ...parseWorkspaceViewRegistry(sources.viewIds),
    section: sources.read(sectionPath),
  };
}

/** Assert that one view's section loader resolves to its registered component. */
export function assertWorkspaceSectionRegistration({
  chatView,
  componentName,
  sectionLoaders,
  usesRegistryLoader = false,
  viewId,
}) {
  const loaders = [
    ...sectionLoaders.matchAll(
      /^\s*"?([a-z][a-z-]*)"?:\s*\(\)\s*=>\s*import\("@\/components\/sections\/([A-Z][A-Za-z]+)"\)\.then\(\(m\)\s*=>\s*\(\{\s*default:\s*m\.([A-Z][A-Za-z]+),?\s*\}\)\),?$/gm,
    ),
  ];
  const loader = loaders.find((match) => match[1] === viewId);
  assert.ok(loader, `VIEW_REGISTRY view "${viewId}" has no section loader`);
  assert.equal(loader[2], componentName, `${viewId} loads the wrong section module`);
  assert.equal(loader[3], componentName, `${viewId} loads the wrong section export`);
  assert.match(chatView, /VIEW_REGISTRY/);
  assert.match(chatView, /SECTION_COMPONENTS\[view\]/);
  assert.match(chatView, /<RegistrySection id=\{view\} \/>/);
  if (usesRegistryLoader) {
    assert.match(chatView, /SECTION_LOADERS\[entry\.id\]/);
    assert.match(chatView, /dynamic\(load/);
  }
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
