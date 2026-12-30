import { readFileSync } from "node:fs";

/** Read the split ChatView/send path used by request and stream source pins. */
export function readChatRequestSources(importMetaUrl) {
  const paths = [
    "../../src/components/ChatView.tsx",
    "../../src/components/chat/use-send-message.ts",
    "../../src/components/chat/send-run-session.ts",
  ];
  return paths.map((path) => readFileSync(new URL(path, importMetaUrl), "utf8")).join("\n");
}
