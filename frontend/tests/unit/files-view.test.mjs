// files-view.test.mjs — the Files page is navigable and honest.
//
// The page answers one question: which files belong to this conversation, and
// what can I do with each one? It is a single domain, so the body is one titled
// card rather than a tab strip. This suite pins the shared page skeleton and
// the promises the old single-scroll page made that the restructure must not
// quietly drop: every read, every action, and the distinction between "empty"
// and "failed".
//
// node --test tests/unit/files-view.test.mjs — no server, no browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");
const section = read("../../src/components/sections/FilesSection.tsx");
const registry = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");

// The full Tailwind default palette under every utility that paints a colour.
// Agent tokens are not in this set (`agent` is not a family), so any hit is a
// class that bypasses the semantic layer.
const RAW_PALETTE =
  /\b(?:bg|text|border|ring|ring-offset|divide|outline|fill|stroke|from|via|to|placeholder|accent|caret|decoration|shadow)-(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)(?:-\d{2,3})?\b|\b(?:bg|text|border|ring|fill|stroke)-(?:white|black)\b/;

/** A postfix non-null assertion: `file!`, `rows![0]`, `value!;`. */
const NON_NULL_ASSERTION = /[A-Za-z0-9_)\]]!(?=[.;,)\s[])/;

/** Comments mention classes and syntax by name; only code is swept. */
function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
}

test("the section is registered and lazily loaded for the files view id", () => {
  assert.match(registry, /id: "files",[\s\S]*?label: "Files"/);
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/FilesSection"\)\.then\(\(m\) => \(\{ default: m\.FilesSection \}\)\)/,
  );
});

test("the page opens with PageHeader and keeps the one-sentence description", () => {
  assert.match(section, /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(section, /<PageHeader\b[\s\S]*?title="Files"/);
  assert.match(
    section,
    /description="Upload documents for the agent to read \(PDF, Word, Excel, slides are converted automatically\), and preview or download files it creates\."/,
  );
});

test("the page has one domain, so the body is a titled card and not a tab strip", () => {
  // The only read is this conversation's upload list; a tab strip over one
  // domain would be navigation theatre. The block still gets its own title.
  assert.doesNotMatch(section, /<PageTabs\b/, "one domain does not need tabs");
  assert.match(section, /import\s*\{[^}]*SettingsCard[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(section, /<SettingsCard\b[\s\S]*?title="Uploaded files"/);
});

test("every existing read and action survives the restructure", () => {
  for (const pin of [
    /listUploads\(props\.threadId\)/,
    /uploadFiles\(props\.threadId, e\.target\.files\)/,
    /deleteUpload\(props\.threadId, name\)/,
    /artifactUrl\(/,
    /previewArtifact\(props\.threadId, `outputs\/\$\{name\}`\)/,
    /previewArtifact\(props\.threadId, name\)/,
    /RefreshCw className="size-3\.5" \/> Refresh/,
    /"Uploading…" : "Upload files"/,
    /aria-label=\{`Preview \$\{f\.name\}`\}/,
    /aria-label=\{`Download \$\{f\.name\}`\}/,
    /aria-label=\{`Delete \$\{f\.name\}`\}/,
    /title=\{`Preview \$\{preview\.name\}`\}/,
    /<ConfirmDialog/,
    /confirmLabel="Delete"/,
  ]) {
    assert.match(section, pin, `missing retained behavior: ${pin}`);
  }
});

test("the list read owns its states and a failed action does not hide the list", () => {
  // The list read is a stable callback keyed on its conversation and feedback
  // setters, so its effect follows the actual read boundary…
  assert.match(section, /const load = useCallback\(/);
  assert.match(section, /\}, \[props\.threadId, setActionError, setListError, setLoading\]\);/);
  assert.match(section, /useReadMutationFeedback\(false\)/);
  assert.match(section, /useInitialLoad\(load\)/, "the shared hook owns the initial effect wiring");
  // …and StateBoundary renders error, loading, empty or the rows in that order.
  assert.match(section, /<StateBoundary[\s\S]*?loading=\{loading\}/);
  assert.match(section, /<StateBoundary[\s\S]*?error=\{listError\}/);
  assert.match(section, /<StateBoundary[\s\S]*?empty=\{files\.length === 0\}/);
  assert.match(section, /<StateBoundary[\s\S]*?onRetry=\{\(\) => void load\(\)\}/);
  // An upload/preview/delete failure keeps its own box; only the read owns the
  // boundary, so a failed action never replaces a good list with an error.
  assert.match(section, /actionError && <ErrorBox message=\{actionError\}/);
});

test("the empty and unselected states keep their exact sentences", () => {
  assert.match(section, /title="No conversation selected"/);
  assert.match(section, /uploads belong to a conversation\./);
  assert.match(section, /title="No files yet"/);
  assert.match(section, /Supported: PDF, Word, Excel, PowerPoint, text and more\./);
  assert.match(section, /file\(s\) uploaded\. The agent can now read them\./);
});

test("no raw palette class, no suppressed check and no non-null assertion", () => {
  const code = stripComments(section);
  assert.doesNotMatch(code, RAW_PALETTE, "raw palette class");
  assert.doesNotMatch(
    code,
    /@ts-ignore|@ts-expect-error|eslint-disable|\bas any\b/,
    "suppressed check",
  );
  assert.doesNotMatch(code, NON_NULL_ASSERTION, "non-null assertion");
  assert.doesNotMatch(code, /window\.confirm/, "window.confirm");
});
