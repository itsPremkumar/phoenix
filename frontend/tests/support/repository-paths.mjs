import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

/** Provide frontend and repository-root reads to authority contract tests. */
export function createFrontendRepositoryContext(metaUrl) {
  const testDirectory = path.dirname(fileURLToPath(metaUrl));
  const frontendRoot = path.resolve(testDirectory, "..", "..");
  const repositoryRoot = path.resolve(frontendRoot, "..");

  return {
    frontendRoot,
    repositoryRoot,
    readFrontend: (relativePath) => fs.readFileSync(path.join(frontendRoot, relativePath), "utf8"),
    readRepository: (relativePath) =>
      fs.readFileSync(path.join(repositoryRoot, relativePath), "utf8"),
  };
}
