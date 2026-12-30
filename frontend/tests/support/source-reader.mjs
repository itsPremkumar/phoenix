import { readFileSync } from "node:fs";

/** Create a source reader rooted at a caller-relative frontend source directory. */
export function createSourceReader(importMetaUrl, sourceRoot = "../../src/") {
  const root = new URL(sourceRoot, importMetaUrl);
  return (relativePath) => readFileSync(new URL(relativePath, root), "utf8");
}
