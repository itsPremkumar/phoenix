import { readFileSync } from "node:fs";
import ts from "typescript";

const urls = new Map();
export function moduleUrl(name) {
  if (urls.has(name)) return urls.get(name);
  let source = readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8");
  // Pure modules with no imports are loaded directly; modules whose relative
  // imports must resolve to the transpiled form get rewritten. A type-only
  // `import type` erases during transpile, so `@/types/chat` needs no entry
  // here — it never survives into the emitted JavaScript.
  source = source.replace(/from "\.\/(api-client|sse-reducer|http|chat-support-id|preferences|reasoning-effort)"/g, (_, dependency) => `from "${moduleUrl(dependency)}"`);
  // Generated protocol constants are a real value import from the config-driven
  // module; resolve it to its transpiled data URL like any other dependency.
  source = source.replace(/from "@\/lib\/generated\/protocol"/g, () => `from "${moduleUrl("generated/protocol")}"`);
  const compiled = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const url = `data:text/javascript;base64,${Buffer.from(compiled).toString("base64")}`;
  urls.set(name, url);
  return url;
}
