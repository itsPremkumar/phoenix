// ui-field-skeleton-a11y.test.mjs - Field must name one thing, SkeletonList
// must say it is loading.
//
// WHY REAL RENDERS. Both are plain markup decisions (which element is the
// label attached to, where the hint lives, what a loading region announces),
// so the test renders them through `react-dom/server` exactly as
// ui-primitives-a11y.test.mjs does: ui.tsx is transpiled, its two runtime
// imports point at the installed React and a no-op a11y stub, and the markup
// is asserted directly.
import assert from "node:assert/strict";
import test from "node:test";
import ts from "@typescript/typescript6";
import { createRenderHarness } from "./_render-harness.mjs";

const { resolveUrl, read, toDataUrl, transpile, reactRewrites } = createRenderHarness(
  import.meta.url,
);
const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const ui = await import(
  toDataUrl(
    reactRewrites(transpile(read("../../src/components/ui.tsx"), { jsx: ts.JsxEmit.ReactJSX })),
  )
);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

test("Field labels a single control with htmlFor and describes it with the hint", () => {
  const markup = renderToStaticMarkup(
    h(
      ui.Field,
      { label: "Project name", hint: "Required." },
      h("input", { defaultValue: "Atlas" }),
    ),
  );

  const label = markup.match(/<label\b([^>]*)>(.*?)<\/label>/);
  assert.ok(label, "Field must render a label element");
  // THE REGRESSION: the hint used to sit inside the label, so it joined the
  // accessible name ("Project name Required."). The label's whole content is
  // the label text.
  assert.equal(label[2], "Project name", "the hint must not be part of the label");

  const controlId = label[1].match(/\bfor="([^"]+)"/)?.[1];
  assert.ok(controlId, "the label must point at its control with htmlFor");

  const input = markup.match(/<input\b([^>]*)\/?>/);
  assert.ok(input, "the control must render");
  assert.match(
    input[1],
    new RegExp(`\\bid="${escapeRegExp(controlId)}"`),
    "the control carries the id the label names",
  );

  const hintId = markup.match(/<span\b[^>]*\bid="([^"]+)"[^>]*>Required\.<\/span>/)?.[1];
  assert.ok(hintId, "the hint must render as a sibling with its own id");
  assert.match(
    input[1],
    new RegExp(`\\baria-describedby="${escapeRegExp(hintId)}"`),
    "the hint is the control's description, not its name",
  );
});

test("Field keeps a caller's own aria-describedby and adds the hint to it", () => {
  const markup = renderToStaticMarkup(
    h(
      ui.Field,
      { label: "Name", hint: "Short." },
      h("input", { "aria-describedby": "format-note" }),
    ),
  );
  const describedBy = markup.match(/aria-describedby="([^"]+)"/)?.[1];
  assert.ok(describedBy, "the control must keep a description");
  assert.match(describedBy, /^format-note /, "the caller's description comes first");
  assert.equal(describedBy.split(" ").length, 2, "the hint is appended, not dropped");
});

test("Field does not wrap a composite in one label", () => {
  const markup = renderToStaticMarkup(
    h(
      ui.Field,
      { label: "Project folder", hint: "Optional." },
      h(
        "div",
        { className: "flex gap-2" },
        h("input", { "aria-label": "Folder path" }),
        h("button", { type: "button" }, "Browse"),
      ),
    ),
  );

  const label = markup.match(/<label\b([^>]*)>(.*?)<\/label>/);
  assert.ok(label, "Field must still render a visible label");
  assert.doesNotMatch(label[1], /\bfor=/, "a composite has no single control to point at");
  assert.match(markup, /<fieldset/, "the composite is a named group");
  assert.match(markup, /aria-labelledby="[^"]+"/, "the group is named by the label");
  assert.match(markup, /aria-describedby="[^"]+"/, "the group is described by the hint");
  // The wrapper was the only child, and it must not have been cloned into a
  // pretend control: no id on the div that holds the input and button.
  assert.doesNotMatch(markup, /<div class="flex gap-2"[^>]*\bid=/, "a wrapper is not a control");
});

test("SkeletonList announces what is loading instead of pulsing silently", () => {
  const markup = renderToStaticMarkup(h(ui.SkeletonList, { rows: 2, what: "conversations" }));
  assert.match(markup, /^<output/, "the root is a status region");
  assert.match(markup, /aria-live="polite"/);
  assert.match(markup, /aria-busy="true"/);
  assert.match(markup, /Reading conversations/, "the region names what is being read");
  assert.match(markup, /data-loading-what="conversations"/);
  assert.equal(
    markup.match(/animate-pulse/g)?.length,
    2,
    "the requested number of rows still renders",
  );
});

test("SkeletonList defaults to a named read rather than silence", () => {
  const markup = renderToStaticMarkup(h(ui.SkeletonList, {}));
  assert.match(markup, /Reading content…/);
  assert.equal(markup.match(/animate-pulse/g)?.length, 4, "the default row count is unchanged");
});
