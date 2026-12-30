import ts from "@typescript/typescript6";
import { createInlineTestModuleTools } from "./test-modules.mjs";

/** Load the real mention grouping module with its JSX runtime and icons stubbed. */
export async function loadMentionPalette(baseUrl) {
  const { dataUrl, read, transpile } = createInlineTestModuleTools(baseUrl);
  const jsxRuntime = dataUrl(`
export const Fragment = Symbol("Fragment");
export function jsx(type, props, key) { return { type, props, key }; }
export function jsxs(type, props, key) { return { type, props, key }; }
`);
  const lucide = dataUrl(`
export const ArrowLeftRight = () => null;
export const AtSign = () => null;
export const Users = () => null;
`);
  const source = read("../../src/lib/mention-palette.tsx").replace(
    'from "lucide-react"',
    `from "${lucide}"`,
  );
  const compiled = transpile(source, { jsx: ts.JsxEmit.ReactJSX }).replace(
    'from "react/jsx-runtime"',
    `from "${jsxRuntime}"`,
  );
  const { mentionSections } = await import(dataUrl(compiled));

  const row = (overrides = {}) => ({
    id: "bot:ada",
    mode: "mention",
    token: "@bot:ada",
    title: "Ada",
    subtitle: "Agent",
    badge: "@ada",
    avatar: "",
    status: null,
    resolves: ["ada"],
    refusal: null,
    ...overrides,
  });
  const everyone = (resolves) =>
    row({
      id: "everyone",
      mode: "everyone",
      token: "@everyone",
      title: "@everyone",
      badge: "everyone",
      resolves,
    });

  return { mentionSections, row, everyone };
}
