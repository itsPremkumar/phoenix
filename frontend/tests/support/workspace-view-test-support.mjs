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
