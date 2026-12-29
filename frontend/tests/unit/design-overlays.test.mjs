// Source-contract tests for the overlay primitives (design system, batch B).
//
// The overlays are additive and rendered by no page yet, so - like the batch A
// primitives test - there is no surface to drive with a DOM test. What can be
// pinned now is the contract that makes them safe to adopt later: they exist,
// they speak only the semantic token vocabulary, they never suppress the type
// checker or the linter, and the accessibility behaviour the brief requires is
// wired in the source rather than merely promised in a comment.
//
// Escape handling and focus restore deliberately live in the shared
// `useFocusTrap` hook (lib/a11y.ts) instead of being re-implemented per overlay,
// so the assertions below check that each overlay delegates to it and that the
// hook still owns those two behaviours.

import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const DIR = new URL("../../src/components/primitives/overlays/", import.meta.url);
const A11Y = new URL("../../src/lib/a11y.ts", import.meta.url);
const SHARED_MODAL = new URL("../../src/components/primitives/overlays/useBackdropDismiss.ts", import.meta.url);
const FILES = ["Dialog.tsx", "ConfirmDialog.tsx", "Sheet.tsx"];

function read(name) {
  return readFileSync(fileURLToPath(new URL(name, DIR)), "utf8");
}

/**
 * Blank out comments before scanning for class names and banned constructs.
 * A comment explaining a rule legitimately names the thing it forbids, and a
 * sweep that read comments would fail on its own documentation.
 */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("every overlay file exists and marks its root with data-slot", () => {
  for (const name of FILES) {
    assert.ok(read(name).trim().length > 0, `${name} must exist and not be empty`);
    assert.match(read(name), /data-slot=/, `${name} must mark its root with data-slot`);
  }
  assert.match(read("Dialog.tsx"), /data-slot="dialog"/);
  assert.match(read("Sheet.tsx"), /data-slot="sheet"/);
});

test("Dialog and Sheet are modal dialogs labelled by their title", () => {
  for (const name of ["Dialog.tsx", "Sheet.tsx"]) {
    const source = read(name);
    assert.match(source, /<dialog/, `${name} must be a native dialog`);
    assert.match(source, /aria-modal="true"/, `${name} must promise modality`);
    assert.match(source, /aria-labelledby=\{titleId\}/, `${name} must be labelled by its title`);
    assert.match(source, /if \(!open\) return null/, `${name} must render nothing when closed`);
    assert.match(source, /useModalShell\(open, onClose\)/, `${name} must use the shared modal shell`);
    assert.match(source, /onClick=\{closeFromBackdrop\}/, `${name} must wire the backdrop click`);
    assert.match(source, /aria-label="Close/, `${name}'s icon-only close control needs a name`);
  }
  const shared = readFileSync(fileURLToPath(SHARED_MODAL), "utf8");
  assert.match(shared, /e\.target === e\.currentTarget/, "only a backdrop click can dismiss");
  const dialog = read("Dialog.tsx");
  assert.match(
    dialog,
    /aria-describedby=\{description \? descriptionId : undefined\}/,
    "Dialog must describe itself with the description only when one exists",
  );
  // Without a height cap the centred panel grows past the viewport, and the
  // body's `overflow-y-auto` never engages because the panel height is
  // indefinite - long content is then clipped behind a locked page.
  assert.match(dialog, /max-h-full/, "Dialog must cap its height to the viewport");
  assert.match(dialog, /min-h-0/, "the scroll body must be allowed to shrink below its content");
  assert.match(dialog, /shrink-0/, "header and footer must keep their size while the body scrolls");
});

test("overlays dismiss only when the press itself started on the backdrop", () => {
  // A drag that starts inside the panel and ends on the backdrop dispatches
  // its click on the nearest common ancestor - the backdrop container - so a
  // click-only check would discard the user's work mid-selection.
  for (const name of ["Dialog.tsx", "Sheet.tsx"]) {
    const source = read(name);
    assert.match(source, /onPointerDown=\{trackPress\}/, `${name} must record where the press started`);
  }
  const shared = readFileSync(fileURLToPath(SHARED_MODAL), "utf8");
  assert.match(shared, /pressedOnBackdrop\.current = e\.target === e\.currentTarget/);
  assert.match(shared, /e\.target === e\.currentTarget && pressedOnBackdrop\.current/);
});

test("Dialog and Sheet delegate Escape and focus return to the shared trap", () => {
  for (const name of ["Dialog.tsx", "Sheet.tsx"]) {
    const source = read(name);
    assert.match(source, /useModalShell\(open, onClose\)/, `${name} must delegate lifecycle to the shared shell`);
  }
  const shared = readFileSync(fileURLToPath(SHARED_MODAL), "utf8");
  assert.match(shared, /useFocusTrap\(panelRef, open, onClose\)/);
  assert.match(shared, /useScrollLock\(open\)/);
  const a11y = readFileSync(fileURLToPath(A11Y), "utf8");
  assert.match(a11y, /e\.key === "Escape"/, "useFocusTrap must handle Escape");
  assert.match(a11y, /previouslyFocused\.focus\(\)/, "useFocusTrap must return focus to the opener");
});

test("ConfirmDialog focuses the safe action first for destructive confirms", () => {
  const source = read("ConfirmDialog.tsx");
  assert.match(
    source,
    /destructive\s*\?\s*cancelRef\.current\s*:\s*confirmRef\.current/,
    "destructive confirms must focus Cancel, everything else must focus Confirm",
  );
  assert.match(source, /requestAnimationFrame/, "focus must be applied after the trap's own autofocus frame");
});

test("ConfirmDialog keeps a rejected onConfirm open and shows the error inline", () => {
  const source = read("ConfirmDialog.tsx");
  assert.match(source, /await onConfirm\(\)/, "onConfirm may be async");
  assert.match(source, /catch \(cause\)/, "a rejection must be caught");
  assert.match(source, /setError\(messageOf\(cause\)\)/, "the rejection reason must be surfaced");
  assert.match(source, /role="alert"/, "the inline error must be announced");
  assert.match(source, /open=\{open\}/, "visibility stays owned by the caller's open prop");
  assert.match(source, /loading=\{pending\}/, "the confirm button must disable and show a busy label while pending");
  assert.doesNotMatch(source, /window\.confirm/);
});

test("ConfirmDialog cannot be dismissed while the confirmed action is in flight", () => {
  const source = read("ConfirmDialog.tsx");
  // Every dismissal path - Escape and the focus trap, the backdrop, the
  // header ✕, and the Cancel button - funnels through the gated handler.
  assert.match(source, /const requestCancel = React\.useCallback\(\(\) => \{\s*if \(pendingRef\.current\) return;\s*onCancel\(\);/s);
  assert.match(source, /<Dialog\s+open=\{open\}\s+onClose=\{requestCancel\}/s, "Escape, backdrop and the header ✕ route through the gate");
  assert.match(source, /onClick=\{requestCancel\}/, "the Cancel button routes through the same gate");
  assert.match(source, /disabled=\{pending\}/, "the inert Cancel button must say so visibly");
});

test("ConfirmDialog never clears an in-flight action from the open transition", () => {
  const source = read("ConfirmDialog.tsx");
  // A dismiss used to reset `pending`, so reopening offered a second confirm
  // of the same destructive action while the first was still running.
  assert.match(source, /if \(!pendingRef\.current\) setPending\(false\)/, "the closed transition must leave an in-flight action alone");
  assert.match(source, /if \(pendingRef\.current\) return;\s*pendingRef\.current = true;/, "a second confirm is refused synchronously, before re-render");
  assert.match(source, /finally \{\s*pendingRef\.current = false;\s*setPending\(false\);/, "only the settled promise clears pending");
});

// The full Tailwind default palette, plus white/black, under every utility that
// paints a colour. Agent tokens are not in this set (`agent` is not a family),
// so any hit is a class that bypasses the semantic layer.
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
const HEX_COLOUR = /#[0-9a-fA-F]{3,8}\b/g;

test("overlays use agent semantic tokens, never a raw palette value", () => {
  const offenders = [];
  for (const name of FILES) {
    const source = stripComments(read(name));
    for (const match of source.matchAll(RAW_PALETTE)) offenders.push(`${name}: ${match[0]}`);
    for (const match of source.matchAll(HEX_COLOUR)) offenders.push(`${name}: ${match[0]}`);
  }
  assert.deepEqual(offenders, [], `raw palette values must not appear: ${offenders.join(", ")}`);
});

test("overlays never use the 10px type size", () => {
  for (const name of FILES) {
    assert.doesNotMatch(stripComments(read(name)), /text-\[10px\]/, `${name} must not use text-[10px]`);
  }
});

test("overlays never suppress the type checker or the linter", () => {
  const banned = [/@ts-ignore/, /@ts-expect-error/, /\bas\s+any\b/, /\bas\s+unknown\s+as\b/, /eslint-disable/];
  for (const name of FILES) {
    const source = read(name);
    for (const pattern of banned) {
      assert.doesNotMatch(source, pattern, `${name} must not suppress diagnostics (${pattern})`);
    }
  }
});

test("overlays never use a non-null assertion", () => {
  // `x!` is banned; `!x` (negation) and `!==` are not what this looks for.
  for (const name of FILES) {
    assert.doesNotMatch(
      stripComments(read(name)),
      /[\w)\]]!(?!=)/,
      `${name} must narrow instead of asserting non-null`,
    );
  }
});
