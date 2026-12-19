// status-vocabulary.test.mjs - one rule for a status this build may not know.
//
// Three renderers answered the unknown state differently: the shared
// StatusBadge said "not reported" (as if the server had sent nothing), the bot
// detail badge showed the raw value with a marker, and the agent dot could not
// represent it at all (an undefined class and name). The rule now lives in
// lib/status-vocabulary.ts: absent is "not reported"; known has a human name;
// anything else is the server's own word, verbatim, in the neutral tone.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const SRC = new URL("../../src/", import.meta.url);
const read = (relative) => readFileSync(new URL(relative, SRC), "utf8");
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      ...extra,
    },
  }).outputText;
const dataUrl = (code) =>
  `data:text/javascript;charset=utf-8,${encodeURIComponent(code)}`;

const utilsUrl = dataUrl(
  'export function cn(...inputs) { return inputs.flat(Infinity).filter((value) => typeof value === "string" && value).join(" "); }',
);
const vocabularyUrl = dataUrl(transpile(read("lib/status-vocabulary.ts")));

const agentsDotUrl = dataUrl(
  transpile(read("components/agents/shared/StatusDot.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"@\/lib\/status-vocabulary"/, `from "${vocabularyUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);

const badgeUrl = dataUrl(
  transpile(read("components/primitives/Badge.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"react"/, `from "${resolveUrl("react")}"`)
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);

const statusBadgeUrl = dataUrl(
  transpile(read("components/primitives/StatusBadge.tsx"), {
    jsx: ts.JsxEmit.ReactJSX,
  })
    .replace(/from\s+"@\/lib\/utils"/, `from "${utilsUrl}"`)
    .replace(/from\s+"\.\/Badge"/, `from "${badgeUrl}"`)
    .replace(/from\s+"@\/lib\/status-vocabulary"/, `from "${vocabularyUrl}"`)
    .replace(
      /from\s+"react\/jsx-runtime"/,
      `from "${resolveUrl("react/jsx-runtime")}"`,
    ),
);

const vocabulary = await import(vocabularyUrl);
const { StatusDot } = await import(agentsDotUrl);
const { StatusBadge } = await import(statusBadgeUrl);
const { createElement: h } = await import(resolveUrl("react"));
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

// ── The shared rule ───────────────────────────────────────────────────────

test("an absent status is not reported, never a guessed state", () => {
  for (const absent of [null, undefined, "", "   "]) {
    assert.deepEqual(vocabulary.readAgentStatus(absent), {
      label: "not reported",
      reported: null,
      known: false,
    });
  }
});

test("every known agent status keeps its human name", () => {
  for (const status of vocabulary.AGENT_STATUSES) {
    const reading = vocabulary.readAgentStatus(status);
    assert.equal(reading.known, true);
    assert.equal(reading.reported, status);
    assert.equal(reading.label, vocabulary.STATUS_LABELS[status]);
  }
});

test("an unrecognised status is kept verbatim, never snapped to a known one", () => {
  for (const unknown of ["hibernating", "toString", "__proto__"]) {
    assert.deepEqual(vocabulary.readAgentStatus(unknown), {
      label: unknown,
      reported: unknown,
      known: false,
    });
  }
});

test("a caller-owned vocabulary labels only what it knows", () => {
  const lifecycle = ["active", "paused", "disabled"];
  assert.deepEqual(vocabulary.readStatus("active", lifecycle), {
    label: "active",
    reported: "active",
    known: true,
  });
  assert.deepEqual(vocabulary.readStatus("retired", lifecycle), {
    label: "retired",
    reported: "retired",
    known: false,
  });
  assert.equal(
    vocabulary.readStatus("active", lifecycle, { active: "Working" }).label,
    "Working",
    "a label map renames only the known values",
  );
});

// ── The three renderers ──────────────────────────────────────────────────

test("the agent dot represents an unknown status with a neutral fill and its own name", () => {
  const markup = renderToStaticMarkup(h(StatusDot, { status: "hibernating" }));
  assert.match(markup, /aria-label="hibernating"/);
  assert.doesNotMatch(markup, /undefined/);
  assert.match(markup, /bg-agent-ink-tertiary/, "unknown is neutral, not a borrowed status hue");
});

test("the agent dot keeps its known colours and caller override", () => {
  const online = renderToStaticMarkup(h(StatusDot, { status: "online" }));
  assert.match(online, /aria-label="Online"/);
  assert.match(online, /bg-agent-status-online/);
  const overridden = renderToStaticMarkup(
    h(StatusDot, { status: "online", label: "Status not reported" }),
  );
  assert.match(overridden, /aria-label="Status not reported"/);
});

test("the shared badge shows an unknown status verbatim in the neutral tone", () => {
  const markup = renderToStaticMarkup(h(StatusBadge, { status: "hibernating" }));
  assert.match(markup, />hibernating</);
  assert.match(markup, /data-tone="neutral"/);
  assert.doesNotMatch(markup, /not reported/, "something WAS reported");
});

test("the shared badge still distinguishes unreported from known", () => {
  assert.match(renderToStaticMarkup(h(StatusBadge, { status: null })), /not reported/);
  const known = renderToStaticMarkup(h(StatusBadge, { status: "attention" }));
  assert.match(known, /Needs attention/);
  assert.match(known, /data-status="attention"/);
});
