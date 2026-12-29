// completion-view.test.mjs — the Completion engine view is reachable and honest.
//
// Two separate contracts, tested together because they fail together:
//
//  1. **Reachability.** A section that is not in the view registry is dead
//     code. Since Wave 7.1 there is one registry (`VIEW_REGISTRY` in
//     lib/workspace-view.ts): the id's entry carries the union membership,
//     the tab row (label/icon/blurb/category/tabOrder), the routable list
//     (derived VIEW_IDS) and the section loader ChatView renders from.
//
//  2. **Honesty.** This panel answers "did the work actually succeed?", so the
//     difference between the answers is the whole product: an unreadable
//     ledger is not an empty one, an absent list is not an empty list, a
//     waived gate is not a pass, a stale pass is not a current one, a gate
//     with no evidence is not a failed gate, and observe mode never claims a
//     completion it did not apply. Every state it renders has to stay
//     distinguishable.
//
// node --test src/lib/*.test.mjs — no server, no browser, no DOM shim.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const navTabs = read("../../src/components/NavTabs.tsx");
const viewIds = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const chatView = read("../../src/components/chat/WorkspaceSections.tsx");
const section = read("../../src/components/sections/CompletionSection.tsx");
const sharedTabPanel = read("../../src/components/sections/SectionTabPanel.tsx");
const client = read("../../src/lib/completion.ts");

/** Whitespace-normalised copy, for sentences that wrap across source lines. */
const flat = section.replace(/\s+/g, " ");

/**
 * The single registry in lib/workspace-view.ts (Wave 7.1): NavTabs' old
 * hand union and WORKSPACE_TABS rows now live there as VIEW_REGISTRY
 * entries, and ChatView's old per-view dynamic import + render branch is
 * the registry loader + generic map branch. These reachability pins read
 * the registry instead — same intent, canonical home.
 */
const registryBlock = viewIds.slice(
  viewIds.indexOf("export const VIEW_REGISTRY"),
  viewIds.indexOf("] as const"),
);
const registryEntries = [...registryBlock.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g)].map(
  (m) => ({ id: m[1], chunk: m[2] }),
);
const registryIds = registryEntries.map((e) => e.id);
const entryChunk = (id) => registryEntries.find((e) => e.id === id)?.chunk ?? "";
const tabOrderOf = (id) => Number(entryChunk(id).match(/tabOrder: (\d+)/)?.[1]);

/* ── Reachability: four places, or nowhere ─────────────────────────────── */

test("the view id exists in the workspace union, above the pinned triple", () => {
  // The registry keeps the former union's source order: `reliability` stays
  // the terminal member, `sentinel` -> `effects` -> `reliability` stay three
  // adjacent members, and `completion` sits immediately above `mods`.
  const at = (id) => registryIds.indexOf(id);
  assert.ok(at("completion") !== -1, "completion is in the registry");
  assert.equal(at("mods"), at("completion") + 1, "completion immediately precedes mods");
  assert.equal(at("sentinel"), at("mods") + 1, "mods immediately precedes sentinel");
  assert.equal(at("effects"), at("sentinel") + 1, "effects immediately follows sentinel");
  assert.equal(at("reliability"), at("effects") + 1, "reliability immediately follows effects");
});

test("reliability stays terminal and the sentinel → effects → reliability triple stays adjacent", () => {
  assert.equal(registryIds.at(-1), "reliability", "reliability is the terminal registry member");
  const triple = registryIds.slice(registryIds.indexOf("sentinel"), registryIds.indexOf("sentinel") + 3);
  assert.deepEqual(triple, ["sentinel", "effects", "reliability"]);
});

test("NavTabs declares no hand union of its own any more", () => {
  // Wave 7.1 put the union in the registry; a second hand-written union in
  // NavTabs is the drift this refactor removed. NavTabs re-exports the type.
  assert.doesNotMatch(navTabs, /export type WorkspaceView =/);
  assert.match(
    navTabs,
    /export type \{[^}]*WorkspaceView[^}]*\} from "@\/lib\/workspace-view"/,
    "NavTabs re-exports WorkspaceView from the registry module",
  );
});

test("the tab is declared exactly once, with a label and a blurb", () => {
  const entries = registryBlock.match(/\bid: "completion",/g) ?? [];
  assert.equal(entries.length, 1, "a duplicated entry renders twice");
  const chunk = entryChunk("completion");
  assert.match(chunk, /label: "Completion"/);
  assert.match(chunk, /blurb: "[^"]+"/);
  assert.match(chunk, /category: "system"/, "the tab belongs to the system group");
  assert.match(chunk, /icon: ClipboardCheck/, "the row carries the icon it imports");
});

test("the completion row sits immediately before the mods row", () => {
  // WORKSPACE_TABS derives from the registry: the primary row and the More
  // Views dropdown both read it, so tabOrder here is ordering in the menu.
  assert.equal(
    tabOrderOf("mods"),
    tabOrderOf("completion") + 1,
    "completion's tab seat immediately precedes mods'",
  );
});

test("the routable view list declares the id", () => {
  // Without this entry `?view=completion` falls back to `chat` while the nav
  // still shows an active "Completion" label — the defect `run-inspector` and
  // `reliability` each shipped with. VIEW_IDS derives from the same registry
  // entries parsed above, so presence here is presence in the routable list.
  assert.ok(registryIds.includes("completion"), "completion is a registry id");
  assert.ok(
    registryIds.indexOf("completion") < registryIds.indexOf("mods"),
    "the routable list mirrors the union order: completion before mods",
  );
});

test("the section is lazy-imported and rendered for its view id", () => {
  // The loader lives in the section registry (lib/workspace-registry.ts);
  // ChatView builds its components from VIEW_REGISTRY and SECTION_LOADERS
  // and renders this no-prop view through the generic branch.
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/CompletionSection"\)\.then\(\(m\) => \(\{ default: m\.CompletionSection \}\)\)/,
  );
  assert.match(chatView, /VIEW_REGISTRY/);
  assert.match(chatView, /SECTION_COMPONENTS\[view\]/, "generic views render via the registry map");
  assert.match(chatView, /<RegistrySection id=\{view\} \/>/);
  // Registry order keeps completion before effects, as the old render
  // ladder did.
  assert.ok(
    registryIds.indexOf("completion") < registryIds.indexOf("effects"),
    "completion stays before effects in registry order",
  );
});

/* ── Absent is not empty, empty is not absent ──────────────────────────── */

test("an unreadable ledger shows the real reason and never a zero", () => {
  assert.ok(
    section.includes("ledger could not be read"),
    "the failed read is disclosed with its reason",
  );
  // Prettier inserts `{" "}` when it reflows JSX text, so the sentence is
  // pinned as the two contiguous fragments it is made of.
  assert.ok(section.includes("The ledger could not be read:"));
  assert.ok(section.includes('{typeof h.error === "string" ? h.error : "no reason reported"}'));
  assert.match(flat, /every count reads \*not reported\* rather than 0/);
  assert.match(
    section,
    /return count === null \? "not reported" : String\(count\);/,
  );
});

test("absent counts render 'not reported', never 0", () => {
  assert.ok(section.includes("not reported"));
  assert.match(
    section,
    /function countText\(count: number \| null\): string \{\s*return count === null \? "not reported" : String\(count\);/,
  );
  assert.match(
    section,
    /function ratioText\(met: number \| null, total: number \| null\): string \{\s*if \(met === null \|\| total === null\) return "not reported";/,
  );
});

test("an omitted scope list is not an empty scope list", () => {
  // `scopes: null` and `scopes: []` are opposite facts and get two different
  // sentences: no list arrived, versus a measured empty list.
  assert.ok(section.includes("the Gateway sent no scope list"));
  assert.match(section, /title="The Gateway sent no scope list"/);
  assert.match(
    section,
    /This is not a claim that no completion scope was ever opened/,
  );
});

test("an empty scope list says so in its own words", () => {
  assert.match(section, /title="No scopes match this filter"/);
  assert.match(section, /The Gateway answered with an empty list/);
  assert.doesNotMatch(
    section,
    /No scopes match this filter[^"]*no completion scope/i,
  );
});

test("the task and gate lists each keep absent and empty apart", () => {
  assert.match(section, /title="The Gateway sent no task list"/);
  assert.match(section, /title="This scope has no tasks"/);
  assert.match(section, /title="The Gateway sent no gate list"/);
  assert.match(section, /title="This scope has no gates"/);
});

/* ── What a pass may and may not claim ─────────────────────────────────── */

test("a waived gate is a visible decision, never a pass", () => {
  assert.ok(flat.includes("a waived gate is a visible decision"));
  assert.match(flat, /finalization still treats it as a blocker/);
  // Only `passed` earns green; `waived` falls through to the grey default —
  // painting it green is the exact collapse this claim exists to stop.
  assert.match(section, /function gateTone[\s\S]*?default:\s*return "gray";/);
  assert.doesNotMatch(section, /case "waived":\s*return "green"/);
});

test("a stale pass cannot answer for the present", () => {
  // The mandated substring appears in the panel's own docs table; the rendered
  // acknowledgement wraps the same sentence across two source lines, so the
  // render pin tolerates the break.
  assert.ok(section.includes("cannot answer for work done since"));
  assert.match(flat, /a stale pass cannot answer for work done since/);
  assert.match(flat, /It re-runs required gates first/);
});

test("a gate with no evidence is distinct from a failed one", () => {
  assert.ok(section.includes("never been checked"));
  assert.match(
    section,
    /A gate that has never been checked is not a gate that failed/,
  );
  // The distinction is the presence of evidence, not the status word.
  assert.match(section, /const ev = gate\.latest_evidence;/);
  assert.match(section, /ev !== null && ev\.freshness === "current"/);
});

test("observe mode never claims a completion it did not apply", () => {
  assert.ok(section.includes("enforced: false"));
  assert.match(
    section,
    /enforced: false — decision recorded, status unchanged/,
  );
  assert.match(
    section,
    /labelled <span className="font-mono">enforced: false<\/span>/,
  );
  assert.match(
    section,
    /observe mode never claims a completion it did not apply/,
  );
});

/* ── The finalization guard is deliberate, then re-read ────────────────── */

test("the finalize control requires an acknowledgement that starts unchecked", () => {
  assert.match(
    section,
    /const \[acknowledged, setAcknowledged\] = useState\(false\);/,
  );
  assert.match(section, /checked=\{p\.acknowledged\}/);
  assert.match(section, /disabled=\{!p\.acknowledged \|\| p\.acting\}/);
  assert.match(
    section,
    />\s*Finalize\s*</,
    "the guard's button is labelled Finalize",
  );
  // A completed act ticks the box back off, so the next finalize needs a new
  // deliberate acknowledgement.
  assert.match(
    section,
    /setAcknowledged\(false\);\s*\n\s*await Promise\.all\(\[loadDetail/,
  );
});

test("nothing is painted from a click — a mutation re-reads the ledger", () => {
  assert.ok(
    section.includes("re-read the ledger rather than trusting this response"),
  );
  assert.match(
    section,
    /await Promise\.all\(\[loadDetail\(selectedId\), loadList\(\)\]\)/,
  );
  // The route's own response is discarded; only an error is rendered from it.
  assert.match(section, /setActionError\(failureText\(err\)\)/);
});

/* ── The server owns the verdict and the authorisation ─────────────────── */

test("authorisation is never inferred client-side", () => {
  // The sentence wraps across two source lines, so the pin tolerates the break.
  assert.match(flat, /a refusal is rendered as it was written/);
  assert.match(section, /This panel decides nothing about who you are/);
  // No local admin gate: the buttons render for every caller and the server's
  // 403 is the answer. A local `isAdmin` would be the second authority — and
  // it would hide the very refusal that answers.
  assert.doesNotMatch(
    section,
    /\b(isAdmin|is_admin|adminUser|hasAdminRole|system_role|role ===)/,
  );
});

test("each read carries its own failure and names which read it was", () => {
  assert.match(section, /The engine posture read failed: \$\{healthError\}\./);
  assert.match(section, /The check catalog read failed: \$\{checksError\}\./);
  assert.match(section, /The scope list read failed: \$\{listError\}\./);
  // One broken read must not blank the data another returned.
  assert.match(section, /The scope list below is unaffected\./);
  assert.match(section, /The posture above is unaffected\./);
});

test("an unknown status string renders verbatim in a grey badge", () => {
  assert.match(section, /function scopeTone[\s\S]*?default:\s*return "gray";/);
  assert.match(section, /function gateTone[\s\S]*?default:\s*return "gray";/);
  assert.match(section, /function taskTone[\s\S]*?default:\s*return "gray";/);
});

test("the vocabulary rules are stated where the operator reads them", () => {
  // Returned is not verified, not run is not passed: the two collapses this
  // engine exists to prevent, printed in the section's own hint.
  assert.match(
    section,
    /'Returned' is not 'verified', 'not run' is not 'passed'/,
  );
  assert.match(section, /because returned is not verified/);
});

test("the section is wired through the shared client, not through fetch", () => {
  assert.ok(
    !/\bfetch\s*\(/.test(section),
    "components must call the client, never fetch directly",
  );
  assert.match(section, /from "@\/lib\/completion";/);
  assert.match(section, /failureText/);
});

test("the client exposes the helpers the section renders", () => {
  for (const name of [
    "SCOPE_STATUSES",
    "GATE_STATUSES",
    "failureText",
    "countText",
    "gatesPassedText",
    "freshnessText",
    "finalizeScope",
  ]) {
    // `countText` is the section's own helper; every other name must come from
    // the client (or be defined locally — checked by the pins above).
    if (name === "countText") continue;
    assert.ok(
      client.includes(name),
      `${name} must be exported or defined by the completion module`,
    );
  }
});

/* ── The page is navigable: header, tabs, panels ───────────────────────── */

test("the page opens with a PageHeader and groups its domains in PageTabs", () => {
  assert.match(section, /<PageHeader\b/);
  assert.match(section, /title="Completion"/);
  assert.match(section, /<PageTabs\b/);
  assert.match(section, /aria-label="Completion domains"/);
  // Four real domains, each a tab; a label lives in exactly one table.
  for (const label of ["Posture", "Scopes", "Scope detail", "Routes"]) {
    assert.ok(section.includes(`label: "${label}"`), `the ${label} tab is declared`);
  }
});

test("each tab renders a labelled tabpanel from the same label source", () => {
  assert.match(section, /import \{ SectionTabPanel \} from "@\/components\/sections\/SectionTabPanel"/);
  assert.match(section, /<SectionTabPanel label=\{tabLabel\("posture"\)\}/);
  assert.match(sharedTabPanel, /role="tabpanel"/);
  assert.match(sharedTabPanel, /aria-label=\{props\.label\}/);
  // The strip and the panel read one label table, so they cannot drift.
  assert.match(section, /function tabLabel\(id: CompletionTab\): string \{/);
  // Inactive panels are hidden, not unmounted: a look at another tab must not
  // throw away the detail pane's reason/reviewer/verdict inputs.
  assert.match(sharedTabPanel, /hidden=\{!props\.active\}/);
});

/* ── Attribution and per-verb reasons ───────────────────────────────────── */

test("gate approvals and reviews require a named reviewer", () => {
  // An empty name used to be recorded as the reviewer "panel" - an
  // attribution to nobody.
  assert.match(section, /const reviewerMissing = reviewer\.trim\(\) === "";/);
  assert.match(section, /reviewDisabled=\{reviewerMissing\}/);
  assert.match(section, /disabled=\{props\.reviewDisabled\}/);
  assert.doesNotMatch(section, /reviewer \|\| "panel"/);
});

test("cancel, block and gate review each own their reason", () => {
  // One field fed cancelScope, blockTask, approveGate and reviewGate.
  assert.match(section, /const \[cancelReason, setCancelReason\] = useState\(""\);/);
  assert.match(section, /const \[blockReason, setBlockReason\] = useState\(""\);/);
  assert.match(section, /const \[reviewReason, setReviewReason\] = useState\(""\);/);
  assert.match(section, /cancelScope\(p\.scopeId, cancelReason\)/);
  assert.match(section, /blockReason\.trim\(\) \|\| "blocked from the completion panel"/);
  assert.match(section, /approveGate\(\s*p\.scopeId,\s*gate\.gate_id,\s*reviewer\.trim\(\),\s*reviewReason,\s*\)/);
  assert.match(section, /reviewGate\(\s*p\.scopeId,\s*gate\.gate_id,\s*verdict,\s*reviewer\.trim\(\),\s*reviewReason,\s*\)/);
  assert.doesNotMatch(section, /Reason \(cancel\/block\)/);
});
