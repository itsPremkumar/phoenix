import { readdirSync, readFileSync } from "node:fs";

/** Read the Messages shell and every panel module for source-level contract tests. */
export function readMessagesWorkspace(importMetaUrl) {
  const messagesDirectory = new URL("../../src/components/messages/", importMetaUrl);
  const section = new URL("../../src/components/sections/MessagesSection.tsx", importMetaUrl);
  return [
    readFileSync(section, "utf8"),
    ...readdirSync(messagesDirectory)
      .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
      .sort()
      .map((file) => readFileSync(new URL(file, messagesDirectory), "utf8")),
  ].join("\n");
}
