// swarm-preflight-run-card.test.mjs - the feedback between choosing Swarm and
// watching the run.
//
// WHY THIS MIX OF RUNTIME AND SOURCE PINS
// --------------------------------------
// The two new dock components are rendered for real here: they are stateless,
// so a transpiled copy of the shipped source plus the real React server
// renderer observes exactly what an operator would see (topology label, worker
// ceiling, cost hint, the disclosure state of the full board). The ChatView
// wiring is pinned by source, because the claim is "this dock is mounted only
// under this condition" and the chat shell is too large to render in isolation.
//
// RETENTION
// ---------
// Nothing is deleted by the dock: the swarm mode sheet, the send button's
// "Send as swarm" label, the pinned board and Team Ops controls all stay.
// The board simply moves behind the run card's disclosure, and the dispatch
// request itself is unchanged.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { lucideReactUrl as lucideUrl } from "../support/lucide-entry.mjs";
import { createRequire } from "node:module";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => require("node:url").pathToFileURL(require.resolve(specifier)).href;
const React = require("react");
const { renderToStaticMarkup } = require("react-dom/server");

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const chat = [
  read("../../src/components/ChatView.tsx"),
  read("../../src/components/chat/ComposerFooter.tsx"),
  // The run stream request moved into the send-message hook with the split.
  read("../../src/components/chat/use-send-message.ts"),
  // …and the swarm dispatch into its own module when that hook was split.
  read("../../src/components/chat/send-swarm.ts"),
].join("\n");

/** Collapse whitespace so a reflow cannot fail a source pin. */
const flat = (source) => source.replace(/\s+/g, " ");

/** The slice between two markers, both included. */
const between = (source, start, end) => {
  const from = source.indexOf(start);
  assert.notEqual(from, -1, `expected ${JSON.stringify(start)} in the source`);
  const to = source.indexOf(end, from);
  assert.notEqual(to, -1, `expected ${JSON.stringify(end)} after it`);
  return source.slice(from, to + end.length);
};

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");


// The shipped components use the automatic JSX transform (tsconfig
// `jsx: react-jsx`), so their JSX compiles to `react/jsx-runtime` calls. The
// React stub remains only for components that import hooks from "react".
const reactStubUrl = stubUrl(`
import * as React from "${resolveUrl("react")}";
export default React;
`);
const jsxRuntimeStubUrl = stubUrl(`export * from "${resolveUrl("react/jsx-runtime")}";`);

/** Transpile the real component, rewiring only its imports. */
const loadComponent = async (relative, stubs) => {
  let source = read(relative);
  for (const [specifier, url] of Object.entries(stubs)) {
    const pattern = new RegExp(`from\\s*["']${escapeRegExp(specifier)}["']`, "g");
    let matched = false;
    source = source.replace(pattern, () => {
      matched = true;
      return `from "${url}"`;
    });
    if (!matched) throw new Error(`${relative} no longer imports ${specifier}`);
  }
  const code = ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  }).outputText;
  // The automatic JSX runtime import is emitted by the transpiler, not written
  // in the source, so it is rewired on the output rather than through `stubs`.
  const linked = code.replace(/from\s*["']react\/jsx-runtime["']/g, `from "${jsxRuntimeStubUrl}"`);
  return import(`data:text/javascript;base64,${Buffer.from(linked).toString("base64")}`);
};

const renderComponent = async (relative, name, props, stubs) => {
  const module = await loadComponent(relative, stubs);
  const Component = module[name];
  assert.equal(typeof Component, "function", `${relative} exports ${name}`);
  return renderToStaticMarkup(React.createElement(Component, props));
};

const preflightStubs = {
  "lucide-react": lucideUrl,
  "@/lib/chat-modes": moduleUrl("chat-modes"),
};
const cardStubs = {
  react: reactStubUrl,
  "lucide-react": lucideUrl,
};

// ---------------------------------------------------------------------------
// The preflight line: what will run, how, and that it costs more
// ---------------------------------------------------------------------------

test("preflight names the topology, the worker ceiling and the multi-agent cost", async () => {
  const markup = await renderComponent(
    "../../src/components/chat/swarm/SwarmPreflight.tsx",
    "SwarmPreflight",
    { prompt: "Audit the auth module", mode: "debate", concurrency: 8 },
    preflightStubs,
  );
  assert.match(markup, /data-swarm-preflight/, "the preflight is addressable");
  assert.match(markup, /Debate/, "the topology label comes from the mode catalog");
  assert.match(markup, /up to 8 workers/, "the requested ceiling is named");
  assert.match(markup, /multi-agent/i, "the send is named as a multi-agent one");
  assert.match(markup, /cost/i, "the costlier-than-one-answer hint is present");
  assert.match(markup, /Audit the auth module/, "what will run is the draft itself");
});

test("preflight discloses auto sizing, an unknown topology and an empty draft", async () => {
  const markup = await renderComponent(
    "../../src/components/chat/swarm/SwarmPreflight.tsx",
    "SwarmPreflight",
    { prompt: "", mode: "future_topology", concurrency: 0 },
    preflightStubs,
  );
  assert.match(markup, /future_topology/, "an undeclared topology is shown verbatim, never hidden");
  assert.match(markup, /auto-sized/, "0 is the automatic worker pool, not zero workers");
  assert.match(markup, /next message/i, "an empty draft still says what will run");
  assert.doesNotMatch(markup, /up to 0 workers/, "0 must never read as a zero-worker swarm");
});

test("the preflight is rendered only while swarm is the selected send mode", () => {
  const source = flat(chat);
  assert.match(source, /\{swarmModeEnabled && \(/, "the preflight is gated on the swarm mode");
  assert.match(
    source,
    /<SwarmPreflight prompt=\{input\} mode=\{swarmMode\} concurrency=\{swarmConcurrency\} \/>/,
    "the preflight reads the same mode and ceiling the dispatch will send",
  );
  assert.equal(
    (source.match(/<SwarmPreflight /g) ?? []).length,
    1,
    "exactly one preflight, and it is the gated one",
  );
});

// ---------------------------------------------------------------------------
// Dispatch: the request must not change under the new dock
// ---------------------------------------------------------------------------

test("dispatch still posts the same swarm create and run-async request", () => {
  const source = flat(chat);
  assert.match(
    source,
    /send<Record<string, unknown>>\("\/swarms", "POST", sendRequest\.create\)/,
    "the create request is unchanged",
  );
  assert.match(
    source,
    /send\(sendRequest\.runAsyncPath\(swarmId\), "POST", SWARM_RUN_ASYNC_BODY\)/,
    "the run-async request is unchanged",
  );
  assert.match(source, /setPinnedSwarmId\(swarmId\)/, "the created swarm is still pinned");
  assert.match(
    source,
    /const sendRequest = buildSwarmSendRequest\(\{ swarmModeEnabled, content, swarmMode, swarmConcurrency,/,
    "the dispatch still derives its body from the one send decision",
  );
});

// ---------------------------------------------------------------------------
// The run card and the board disclosure
// ---------------------------------------------------------------------------

test("the run card renders only for a dispatched swarm", async () => {
  const idle = await renderComponent(
    "../../src/components/chat/swarm/SwarmRunCard.tsx",
    "SwarmRunCard",
    { swarmId: null, boardOpen: false, onToggleBoard() {} },
    cardStubs,
  );
  assert.equal(idle, "", "an idle chat renders no run card");

  const running = await renderComponent(
    "../../src/components/chat/swarm/SwarmRunCard.tsx",
    "SwarmRunCard",
    { swarmId: "swm-42", boardOpen: false, onToggleBoard() {} },
    cardStubs,
  );
  assert.match(running, /data-swarm-run-card/);
  assert.match(running, /swm-42/, "the card names the swarm it follows");
});

test("the full board opens on demand from the run card", async () => {
  const board = React.createElement("p", null, "full board here");
  const closed = await renderComponent(
    "../../src/components/chat/swarm/SwarmRunCard.tsx",
    "SwarmRunCard",
    { swarmId: "swm-42", boardOpen: false, onToggleBoard() {}, children: board },
    cardStubs,
  );
  assert.match(closed, /aria-expanded="false"/);
  assert.match(closed, /Open full board/);
  assert.doesNotMatch(closed, /full board here/, "the board is not rendered while closed");

  const open = await renderComponent(
    "../../src/components/chat/swarm/SwarmRunCard.tsx",
    "SwarmRunCard",
    { swarmId: "swm-42", boardOpen: true, onToggleBoard() {}, children: board },
    cardStubs,
  );
  assert.match(open, /aria-expanded="true"/);
  assert.match(open, /Hide full board/);
  assert.match(open, /full board here/, "the board renders once the disclosure is open");
});

test("a stale open flag cannot mount the board without a dispatched swarm", async () => {
  const board = React.createElement("p", null, "full board here");
  const markup = await renderComponent(
    "../../src/components/chat/swarm/SwarmRunCard.tsx",
    "SwarmRunCard",
    { swarmId: null, boardOpen: true, onToggleBoard() {}, children: board },
    cardStubs,
  );
  assert.equal(markup, "", "no swarm id means no card and no board, whatever the flag says");
});

test("ChatView mounts the full board only through the card's disclosure", () => {
  const source = flat(chat);
  assert.match(
    source,
    /\{swarmBoardOpen && \( <SwarmRunBoard swarmId=\{pinnedSwarmId \?\? undefined\} onOpenTeamOps=\{/,
    "the board is behind the disclosure, still pinned to this chat's swarm",
  );
  assert.equal(
    (source.match(/<SwarmRunBoard /g) ?? []).length,
    1,
    "exactly one board mount",
  );
  const dock = between(chat, "<SwarmRunCard", "<Composer");
  assert.match(dock, /<SwarmRunBoard/, "the board lives in the docked card");
  assert.doesNotMatch(dock, /showList/, "chat stays pinned-only; the owner-wide list is Team Ops' opt-in");
  assert.match(
    flat(dock),
    /<SwarmRunCard swarmId=\{pinnedSwarmId\} boardOpen=\{swarmBoardOpen\} onToggleBoard=\{/,
    "the card follows the pinned swarm and owns the disclosure",
  );
});

// ---------------------------------------------------------------------------
// No forbidden construct in the new/modified files
// ---------------------------------------------------------------------------

const COLOUR_PREFIXES = [
  "bg", "text", "border", "ring", "ring-offset", "divide", "outline", "fill",
  "stroke", "from", "via", "to", "placeholder", "accent", "caret", "decoration",
  "shadow",
];
const COLOUR_FAMILIES = [
  "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber",
  "yellow", "lime", "green", "emerald", "teal", "cyan", "sky", "blue",
  "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];
const RAW_PALETTE = new RegExp(
  `\\b(?:${COLOUR_PREFIXES.join("|")})-(?:${COLOUR_FAMILIES.join("|")})(?:-\\d{2,3})?\\b|` +
    `\\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\\b`,
  "g",
);

function forbiddenFindings(source) {
  const body = source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  const findings = [
    ["raw palette class", [...body.matchAll(RAW_PALETTE)].map((m) => m[0])],
    ["10px type", body.match(/text-\[10px\]/g) ?? []],
    ["window.confirm", body.match(/window\.confirm/g) ?? []],
    ["suppressed check", source.match(/@ts-ignore|@ts-expect-error|eslint-disable/g) ?? []],
    ["any cast", body.match(/\bas\s+any\b|\bas\s+unknown\s+as\b/g) ?? []],
    [
      "non-null assertion",
      [...body.matchAll(/[A-Za-z0-9_)\]]!(?=[.;,)(\s[]|$)/g)].map((m) => m[0]),
    ],
  ];
  return findings.filter(([, hits]) => hits.length > 0).map(([label, hits]) => `${label}: ${hits.join(", ")}`);
}

test("no forbidden construct in the new swarm dock files", () => {
  const entries = [
    ["SwarmPreflight.tsx", read("../../src/components/chat/swarm/SwarmPreflight.tsx")],
    ["SwarmRunCard.tsx", read("../../src/components/chat/swarm/SwarmRunCard.tsx")],
    ["ChatView.tsx swarm dock", between(chat, "<SwarmRunCard", "<Composer")],
  ];
  for (const [name, source] of entries) {
    assert.deepEqual(forbiddenFindings(source), [], `${name} introduces a forbidden construct`);
  }
});
