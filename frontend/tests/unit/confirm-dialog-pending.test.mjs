// confirm-dialog-pending.test.mjs - a running destructive action cannot be
// dismissed into a second confirm.
//
// The defect: ConfirmDialog kept `pending` in its own state but let Escape,
// the backdrop and the header ✕ call `onCancel` while `onConfirm` was still
// running. Closing unmounted the dialog and reset `pending`, so reopening
// offered the same destructive action again - a second confirm could start
// while the first was still in flight, and the first ran on silently.
//
// There is no jsdom in this suite, so this is the hooks harness
// `war-room-run-evidence.test.mjs` uses: the REAL ConfirmDialog is evaluated
// with working useState/useRef/useEffect/useCallback, its Dialog and Button
// imports are inert stubs (the element tree is never mounted), and the
// assertions read the props of the elements it produced. The deferred promise
// makes "in flight" an observable state instead of a race.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const dataUrl = (code) => `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

// The focus effect schedules its target on the next frame; the refs are empty
// here (nothing is mounted), so the callback is a no-op - it just has to exist.
globalThis.requestAnimationFrame ??= (callback) => setTimeout(callback, 0);
globalThis.cancelAnimationFrame ??= (id) => clearTimeout(id);

/* ── the hooks harness (same contract as war-room-run-evidence) ──────────── */

const hooksUrl = dataUrl(`
import { createElement } from ${JSON.stringify(resolveUrl("react"))};

let slots = [];
let cursor = 0;
let queued = [];
let dirty = false;

const same = (a, b) =>
  Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((value, index) => Object.is(value, b[index]));

export function useState(initial) {
  const index = cursor++;
  if (!(index in slots)) slots[index] = { value: typeof initial === "function" ? initial() : initial };
  const slot = slots[index];
  const set = (next) => {
    const value = typeof next === "function" ? next(slot.value) : next;
    if (Object.is(value, slot.value)) return;
    slot.value = value;
    dirty = true;
  };
  return [slot.value, set];
}

export function useRef(initial) {
  const index = cursor++;
  if (!(index in slots)) slots[index] = { current: initial };
  return slots[index];
}

export function useCallback(fn, deps) {
  const index = cursor++;
  const previous = slots[index];
  if (!previous || !same(previous.deps, deps)) slots[index] = { fn, deps };
  return slots[index].fn;
}

export function useEffect(effect, deps) {
  const index = cursor++;
  queued.push({ index, effect, deps });
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

async function pass(render, props) {
  cursor = 0;
  queued = [];
  const tree = render(props);
  const effects = queued;
  for (const { index, effect, deps } of effects) {
    const previous = slots[index];
    if (previous && same(previous.deps, deps)) continue;
    if (previous && typeof previous.cleanup === "function") previous.cleanup();
    const cleanup = effect();
    slots[index] = { deps, cleanup };
  }
  await tick();
  await tick();
  return tree;
}

async function settle(render, props) {
  let tree = await pass(render, props);
  for (let round = 0; round < 30 && dirty; round++) {
    dirty = false;
    tree = await pass(render, props);
  }
  return tree;
}

export async function mount(render, props) {
  slots = [];
  dirty = false;
  return settle(render, props);
}

export async function rerender(render, props) {
  dirty = false;
  return settle(render, props);
}

export default { createElement };
`);

const { mount, rerender } = await import(hooksUrl);

/* ── the real component, only its two children stubbed ───────────────────── */

const buttonUrl = dataUrl("export function Button() { return null; }");
const dialogUrl = dataUrl("export function Dialog() { return null; }");

const componentCode = ts
  .transpileModule(read("../../src/components/primitives/overlays/ConfirmDialog.tsx"), {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  })
  .outputText.replace(/from\s+"react"/, `from "${hooksUrl}"`)
  .replace(/from\s+"react\/jsx-runtime"/, `from "${resolveUrl("react/jsx-runtime")}"`)
  .replace(/from\s+"\.\.\/Button"/, `from "${buttonUrl}"`)
  .replace(/from\s+"\.\/Dialog"/, `from "${dialogUrl}"`);

const { ConfirmDialog } = await import(dataUrl(componentCode));

/* ── helpers ──────────────────────────────────────────────────────────────── */

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/** The two action elements ConfirmDialog hands to Dialog's footer. */
const footerButtons = (tree) => tree.props.footer.props.children;

/** The action whose visible label is `label`. */
const byLabel = (tree, label) => footerButtons(tree).find((button) => button.props.children === label);

/* ── tests ────────────────────────────────────────────────────────────────── */

test("an in-flight confirm cannot be cancelled, dismissed, or confirmed twice", async () => {
  const run = deferred();
  let confirms = 0;
  let cancels = 0;
  const props = {
    open: true,
    onCancel: () => {
      cancels += 1;
    },
    onConfirm: () => {
      confirms += 1;
      return run.promise;
    },
    title: "Delete the room?",
    destructive: true,
  };

  let tree = await mount(ConfirmDialog, props);
  const started = byLabel(tree, "Confirm").props.onClick();
  tree = await rerender(ConfirmDialog, props);

  assert.ok(byLabel(tree, "Working…"), "the busy label is shown while the action runs");
  assert.equal(footerButtons(tree)[0].props.disabled, true, "Cancel says visibly that it is inert");

  footerButtons(tree)[0].props.onClick(); // the Cancel button
  tree.props.onClose(); // Escape, the backdrop and the header ✕ all land here
  assert.equal(cancels, 0, "a running destructive action cannot be dismissed");

  byLabel(tree, "Working…").props.onClick();
  assert.equal(confirms, 1, "a second confirm of the same action is refused");

  // Closing and reopening before the promise settles must not offer the
  // action again: the old code reset `pending` on the open transition.
  await rerender(ConfirmDialog, { ...props, open: false });
  tree = await rerender(ConfirmDialog, { ...props, open: true });
  assert.ok(byLabel(tree, "Working…"), "the reopened dialog still reports the action in flight");
  byLabel(tree, "Working…").props.onClick();
  assert.equal(confirms, 1, "reopening is not a second confirm");

  run.resolve();
  await started;
  tree = await rerender(ConfirmDialog, props);
  assert.ok(byLabel(tree, "Confirm"), "after settling, the action can be confirmed again");
});

test("a rejected confirm stays open, announces the reason, and re-enables cancel", async () => {
  const run = deferred();
  const props = {
    open: true,
    onCancel: () => {},
    onConfirm: () => run.promise,
    title: "Archive the project?",
  };

  let tree = await mount(ConfirmDialog, props);
  const started = byLabel(tree, "Confirm").props.onClick();
  tree = await rerender(ConfirmDialog, props);
  assert.ok(byLabel(tree, "Working…"));

  run.reject(new Error("the store refused the change"));
  await started;
  tree = await rerender(ConfirmDialog, props);

  const alert = tree.props.children;
  assert.equal(alert.props.role, "alert", "the failure is announced");
  assert.equal(alert.props.children, "the store refused the change", "the server's own reason is shown");
  assert.ok(byLabel(tree, "Confirm"), "the dialog offers a retry rather than closing");
  assert.equal(footerButtons(tree)[0].props.disabled, false, "Cancel is available again");
});
