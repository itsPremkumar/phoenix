// peer-network-view.test.mjs — source pins for the Alpha Network surfaces.
//
// `PeerNetworkSection.tsx` had no view test at all before this file, which meant
// the peer plane's UI was source-pinned nowhere: `external-alpha` had
// `external-alpha-view.test.mjs` and `peers` had nothing, even though `peers` is
// the surface an operator uses to connect a second installation.
//
// These are *source* pins, not render tests, matching the convention
// `external-alpha-view.test.mjs` already established. They exist for the claims
// that are easy to break silently and invisible in a screenshot.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (file) =>
  readFileSync(new URL(`../../src/components/sections/${file}`, import.meta.url), "utf8");
const lib = (file) => readFileSync(new URL(`../../src/lib/${file}`, import.meta.url), "utf8");

const section = read("PeerNetworkSection.tsx");
const connect = read("PeerConnectPanel.tsx");

// ---------------------------------------------------------------------------
// Security: peer text is untrusted data from another machine.
// ---------------------------------------------------------------------------

test("no peer-plane surface renders remote text as raw HTML", () => {
  for (const [name, source] of [
    ["PeerNetworkSection", section],
    ["PeerConnectPanel", connect],
  ]) {
    assert.doesNotMatch(
      source,
      /dangerouslySetInnerHTML/,
      `${name} must not inject remote text as HTML`,
    );
    assert.doesNotMatch(source, /<iframe/, `${name} must not embed peer content`);
  }
});

test("the connect panel is reachable from the Alpha Network view", () => {
  assert.match(section, /PeerConnectPanel/);
  // A panel that is defined and never mounted is dead code, and the failure would
  // be invisible: the tab would simply look unchanged.
  assert.match(section, /<PeerConnectPanel\s+status=\{status\}/);
});

// ---------------------------------------------------------------------------
// Honesty: a failed read is never an empty panel.
// ---------------------------------------------------------------------------

test("the connect panel keeps its own error rather than sharing one", () => {
  // The parent tab had a single `error` string, so any panel's failure blanked
  // the whole view. Each surface owning its error is what makes a partial read
  // present itself as partial.
  assert.match(connect, /const \[error, setError\] = useState<string \| null>\(null\)/);
  assert.match(connect, /<ErrorBox/);
});

test("a disabled plane is rendered as disabled, with the reason and the env var", () => {
  assert.match(connect, /ALPHA_PEER_NETWORK_ENABLED/);
  // `enabled` is derived once from the status and threaded down, rather than
  // re-derived per panel — one read, one rendering.
  assert.match(connect, /const enabled = status\?\.enabled === true;/);
});

// ---------------------------------------------------------------------------
// The credential is labelled by what it contains.
// ---------------------------------------------------------------------------

test("a full invite is labelled as containing the pairing code and as single use", () => {
  assert.match(connect, /contains your pairing code/);
  assert.match(connect, /safe to share publicly/);
  // "Works only once" is the property a leaked screenshot depends on, so it is
  // stated in the UI rather than only in the docs.
  assert.match(connect, /works only once/);
});

test("a blocked clipboard surfaces a worded remedy instead of claiming success", () => {
  assert.match(connect, /fullCopy\.failed/);
  assert.match(connect, /blocked clipboard access|copy it manually/);
});

test("Copy address only writes an address-only string to the clipboard", () => {
  // The defect: the control mints a fresh address-only invite and swaps the
  // displayed string, so the clipboard still held the full invite - pairing
  // code included - behind a button that promised the opposite.
  const start = connect.indexOf("const copyAddressOnly");
  const end = connect.indexOf("Copy address only");
  assert.ok(start !== -1 && end > start, "the address-only handler is present");
  const handler = connect.slice(start, end);
  // It must actually write to the clipboard ...
  assert.match(handler, /addressCopy\.copy\(/);
  // ... with a string the Gateway built without the pairing code ...
  assert.match(handler, /buildInvite\(\{ includeSecret: false \}\)/);
  // ... and it must never replace the full invite that is on screen.
  assert.doesNotMatch(
    connect,
    /load\(false\)/,
    "no caller may swap the display for an address-only mint",
  );
  assert.doesNotMatch(handler, /setInvite\(/, "the shown invite is not consumed by a copy");
  // A blocked clipboard still offers the address by hand.
  assert.match(connect, /addressCopy\.failed && addressInvite/);
  assert.match(connect, /addressInvite/);
});

test("the shared copy hook disables in flight and reports failure", () => {
  const hook = lib("use-copy-button.ts");
  assert.match(hook, /inFlightRef/);
  assert.match(hook, /if \(inFlightRef\.current\) return false/);
  // A control stuck showing "Copied" is indistinguishable from one that silently
  // failed, so the state must revert.
  assert.match(hook, /setTimeout/);
  assert.match(hook, /setFailed\(true\)/);
});

// ---------------------------------------------------------------------------
// Paste routing, and the QR honesty gate.
// ---------------------------------------------------------------------------

test("a paste is inspected before the textarea consumes it, and text falls through", () => {
  assert.match(connect, /onPaste=\{onPaste\}/);
  assert.match(connect, /looksLikeInvite/);
  // The fall-through branch is the load-bearing half: a handler that ate every
  // paste would make ordinary typing impossible.
  assert.match(connect, /Let the textarea have it|falls through|falls? through/);
});

test("the QR camera and screenshot paths check decoder availability", () => {
  assert.match(connect, /canDecodeQr\(\)/);
  // The capability probe must come from the jsqr-free module: importing it
  // from qr-decode would put jsqr back into the PeerNetwork section chunk.
  assert.match(connect, /import \{ canDecodeQr \} from "@\/lib\/qr-decode-support"/);
  assert.match(connect, /decodeQrFromImageFile/);
  assert.match(connect, /decodeQrFromImageData/);
  assert.match(connect, /isQrScanFrameDue\(now, lastDecodeAt\)/);
  assert.match(connect, /getTracks\(\)\.forEach\(\(track\) => \{\s*track\.stop\(\);/);
});

test("the QR decoder loads the local jsQR implementation lazily and advertises availability", () => {
  const decoder = lib("qr-decode.ts");
  const support = lib("qr-decode-support.ts");
  // jsqr arrives only through the dynamic import inside the decode path, so a
  // surface that merely asks "can this scan?" never downloads it.
  assert.match(decoder, /await import\("jsqr"\)/);
  assert.doesNotMatch(decoder, /^\s*import jsQR from "jsqr"/m);
  // The capability probe lives in a jsqr-free module and is re-exported from
  // the decoder for existing callers.
  assert.match(support, /export function canDecodeQr\(\): boolean \{\s*return true;/);
  assert.doesNotMatch(support, /^\s*import .*jsqr/m);
  assert.match(decoder, /export \{ canDecodeQr \} from "\.\/qr-decode-support"/);
});

// ---------------------------------------------------------------------------
// Delivery receipts stay per recipient.
// ---------------------------------------------------------------------------

test("the thread renders one badge per recipient receipt", () => {
  assert.match(section, /message\.deliveries\.map/);
});

// ---------------------------------------------------------------------------
// The view registry is complete in all three places.
// ---------------------------------------------------------------------------

test("the peers view is registered once in each of the three required places", () => {
  const nav = readFileSync(new URL("../../src/components/NavTabs.tsx", import.meta.url), "utf8");
  const view = lib("workspace-view.ts");
  const chat = readFileSync(
    new URL("../../src/components/chat/WorkspaceSections.tsx", import.meta.url),
    "utf8",
  );
  // Wave 7.1: one registry entry in lib/workspace-view.ts is the union
  // member, the tab row NavTabs derives, and the routable id; ChatView
  // renders it through the generic registry branch.
  const registryBlock = view.slice(
    view.indexOf("export const VIEW_REGISTRY"),
    view.indexOf("] as const"),
  );
  assert.equal((registryBlock.match(/\bid: "peers",/g) ?? []).length, 1, "one registry entry");
  assert.match(nav, /VIEW_REGISTRY/, "NavTabs derives its tabs from the registry");
  assert.match(view, /"peers"/);
  assert.match(chat, /SECTION_COMPONENTS\[view\]/);
  assert.match(chat, /<RegistrySection id=\{view\} \/>/);
});

// ---------------------------------------------------------------------------
// A filtered-empty roster is not an empty one, and action errors are not reads.
// ---------------------------------------------------------------------------

test("a search with no matches is distinguished from an empty roster", () => {
  // The empty state used to say "No peers reported" while the roster had
  // peers that the filter simply excluded.
  assert.match(section, /search\.trim\(\) !== "" && peers\.length > 0 \?/);
  assert.match(section, /No peers match this search/);
  assert.match(section, /Clear search/);
  // The unfiltered empty state keeps its own caveat.
  assert.match(section, /No peers reported/);
  assert.match(section, /not proof that the Internet is unreachable/);
});

test("clipboard and mark-read failures do not land in the page error", () => {
  // The page error box retries the whole network read, which is not the
  // action that failed.
  assert.match(section, /const \[actionError, setActionError\] = useState</);
  const readFn = section.slice(
    section.indexOf("const runRead = async"),
    section.indexOf("const copyPairingCode"),
  );
  assert.ok(readFn.length > 0, "the mark-read handler is present");
  assert.match(readFn, /setActionError\(\{/);
  assert.doesNotMatch(readFn, /setError\(/);
  const copyFn = section.slice(
    section.indexOf("const copyPairingCode"),
    section.indexOf("A count appears"),
  );
  assert.ok(copyFn.length > 0, "the clipboard handler is present");
  assert.match(copyFn, /setActionError\(\{/);
  assert.doesNotMatch(copyFn, /setError\(/);
  // The page box still retries the network read only.
  assert.match(section, /onRetry=\{\(\) => void refresh\(\)\}/);
});
