// chat-shell-claims.test.mjs - the two pure claim helpers in lib/chat-shell.ts.
//
// WHY A LOADER. `chat-shell.ts` has relative imports (`./http`, `./time`, ...),
// so it cannot be imported from a `data:` URL as-is; this reuses the shared
// `moduleUrl` helper with linking stubs for its siblings. The stubs are never
// reached by the two functions under test - they only satisfy ESM linking.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const { conversationListClaim, pluralCount } = await import(
  moduleUrl("chat-shell", {
    stubs: {
      "./http": "export const get = async () => null;",
      "./default-agent": 'export const DEFAULT_AGENT_NAME = "Phoenix";',
      "./time": [
        "export const absoluteStamp = () => null;",
        "export const isRecent = () => false;",
        "export const PRESENCE_WINDOW_SECONDS = 300;",
        "export const relTime = () => null;",
      ].join(" "),
      "./projects": "export const listProjectAgents = async () => [];",
      "./threads-ext": "export const threadTitle = () => null;",
    },
  })
);

const PANEL = new URL(
  "../../src/components/chat-shell/ProjectDetailPanel.tsx",
  import.meta.url
);

test("a failed conversation read is an error, never an empty project", () => {
  // THE DEFECT. The Overview strip tested `rows.length === 0` before the
  // error, so a failed read rendered "No conversations in this project yet."
  // - a claim about the project that nothing measured.
  assert.equal(
    conversationListClaim({ loading: false, error: "Gateway unreachable", count: 0 }),
    "error"
  );
});

test("a read still in flight is loading, not empty", () => {
  assert.equal(
    conversationListClaim({ loading: true, error: null, count: 0 }),
    "loading"
  );
  // An error outranks a concurrent loading flag: the failure is the fact.
  assert.equal(
    conversationListClaim({ loading: true, error: "Gateway unreachable", count: 0 }),
    "error"
  );
});

test("only a readable, finished read may claim empty; rows otherwise", () => {
  assert.equal(
    conversationListClaim({ loading: false, error: null, count: 0 }),
    "empty"
  );
  assert.equal(
    conversationListClaim({ loading: false, error: null, count: 3 }),
    "rows"
  );
});

test("the panel routes both conversation lists through the one claim", () => {
  const panel = readFileSync(PANEL, "utf8");
  const calls = panel.match(/conversationListClaim\(/g) ?? [];
  assert.equal(
    calls.length,
    1,
    "one claim is derived once and shared, so the two lists cannot disagree"
  );
  assert.equal(
    (panel.match(/conversationClaim === "error"/g) ?? []).length,
    2,
    "both the Overview strip and the Conversations tab render the error branch"
  );
  assert.doesNotMatch(
    panel,
    /loadingThreads && threads === null \? \(\s*<SkeletonList/,
    "neither list may branch on loading/emptiness before asking the helper"
  );
  assert.doesNotMatch(
    panel,
    /threadsError \? \(\s*<Failed/,
    "the error branch is the helper's, not an ad-hoc ternary in one list"
  );
});

test("a project switch hides the previous rows and an older read cannot overwrite the new one", () => {
  const panel = readFileSync(PANEL, "utf8");
  // A generation token per read: the project id alone is not enough, because
  // two reads of the same project can also land out of order.
  assert.match(panel, /const threadsSeq = useRef\(0\)/);
  assert.match(panel, /const token = \+\+threadsSeq\.current/);
  assert.equal(
    (panel.match(/threadsSeq\.current === token/g) ?? []).length,
    2,
    "both the success and the failure branch are guarded"
  );
  // The rows are keyed by the project that read them, so a switch shows the
  // loading claim immediately instead of the previous project's conversations.
  assert.match(panel, /threadsRead\?\.projectId === projectId/);
});

test("counted nouns are singular at one and plural otherwise", () => {
  assert.equal(pluralCount(0, "chat"), "0 chats");
  assert.equal(pluralCount(1, "chat"), "1 chat");
  assert.equal(pluralCount(2, "chat"), "2 chats");
  // The plural is a parameter, because not every noun takes a bare `s`.
  assert.equal(pluralCount(1, "more chat"), "1 more chat");
  assert.equal(pluralCount(3, "more chat"), "3 more chats");
  assert.equal(pluralCount(1, "conversation", "conversations"), "1 conversation");
});

test("the header and project menu render counts through the shared helper", () => {
  const header = readFileSync(
    new URL("../../src/components/chat/ChatHeader.tsx", import.meta.url),
    "utf8"
  );
  const menu = readFileSync(
    new URL("../../src/components/chat-shell/ProjectDropdownMenu.tsx", import.meta.url),
    "utf8"
  );
  assert.match(header, /pluralCount\(projectThreadCount, "chat"\)/);
  assert.match(menu, /pluralCount\(threadCount, "chat"\)/);
  assert.doesNotMatch(
    header,
    /\{projectThreadCount\} chats/,
    "the raw template is exactly the '1 chats' defect"
  );
});
