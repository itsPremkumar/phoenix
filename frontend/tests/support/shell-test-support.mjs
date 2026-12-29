import { readFileSync } from "node:fs";

const sharedShellSourcePaths = {
  "shell/AppRail.tsx": "../../src/components/shell/AppRail.tsx",
  "shell/CommandPalette.tsx": "../../src/components/shell/CommandPalette.tsx",
  "shell/CommandPaletteHost.tsx": "../../src/components/shell/CommandPaletteHost.tsx",
};

/** Load the shell source set shared by frontend contract suites. */
export function loadShellSourceFiles(metaUrl, additionalSourcePaths = {}) {
  const read = (relativePath) => readFileSync(new URL(relativePath, metaUrl), "utf8");
  const sourcePaths = { ...sharedShellSourcePaths, ...additionalSourcePaths };
  const files = Object.fromEntries(
    Object.entries(sourcePaths).map(([name, relativePath]) => [name, read(relativePath)]),
  );

  return { files, read };
}
