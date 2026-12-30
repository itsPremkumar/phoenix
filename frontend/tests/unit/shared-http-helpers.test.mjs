// shared-http-helpers.test.mjs — Wave 7.2: the canonical failure/clamp/assert
// helpers in lib/http.ts and the envelope readers in lib/api-envelope.ts.
//
// These pin the exact behaviour the five former clones carried, including
// sentinel.ts's drifted `failureText` (status >= 400, even for an empty
// message) which survives as the `verbatimStatus: "http-error"` option, and
// the two assertReason message shapes (range vs at-most) the clones used.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { stubModuleUrl } from "../support/transitive-import-stubs.mjs";

const http = await import(stubModuleUrl("./http"));
const envelope = await import(stubModuleUrl("./api-envelope"));
const { ApiError, failureText, clampLimit, assertReason, REASON_MIN_LENGTH, REASON_MAX_LENGTH } =
  http;
const { objectOr, measuredCount, optCounts, optStrList, asRecord, record } = envelope;

const withStatus = (status, message) => Object.assign(new Error(message), { status });

/* ── failureText: the default (any numeric status, non-empty message) ───── */

test("failureText keeps a status-carrying refusal verbatim", () => {
  assert.equal(
    failureText(new ApiError(403, "completion mutations require an administrator")),
    "completion mutations require an administrator",
  );
  assert.equal(
    failureText(withStatus(404, "no harness bundle 'b1' is stored")),
    "no harness bundle 'b1' is stored",
  );
  assert.equal(failureText(withStatus(401, "session refused")), "session refused");
  assert.equal(failureText(withStatus(0, "boom")), "boom");
});

test("failureText falls back to errMsg without a usable status message", () => {
  assert.equal(failureText(new Error("network down")), "network down");
  assert.equal(failureText("boom"), "Something went wrong.");
  assert.equal(failureText(null), "Something went wrong.");
  // Empty message: the default clone fell through to errMsg's paraphrase.
  assert.equal(
    failureText(new ApiError(403, "")),
    "Not allowed — your account lacks permission for this action, or the feature is disabled.",
  );
  assert.equal(failureText(new ApiError(500, "")), "");
});

/* ── failureText: sentinel's drift, via verbatimStatus: "http-error" ────── */

test('failureText with verbatimStatus "http-error" preserves sentinel semantics', () => {
  const sentinel = (err) => failureText(err, { verbatimStatus: "http-error" });
  assert.equal(sentinel(withStatus(403, "admin only")), "admin only");
  // The drift: status >= 400 wins even with an empty message (errMsg would
  // have paraphrased the 403 instead).
  assert.equal(sentinel(new ApiError(403, "")), "");
  assert.equal(sentinel(withStatus(500, "")), "");
  // Below 400 the message only survives through errMsg, as before.
  assert.equal(sentinel(new ApiError(0, "Request timed out")), "Request timed out");
  assert.equal(sentinel(withStatus(399, "odd status")), "odd status");
  assert.equal(sentinel(new Error("plain")), "plain");
  assert.equal(sentinel("boom"), "Something went wrong.");
});

/* ── clampLimit: the soft clamp every clone shared ──────────────────────── */

test("clampLimit falls back for non-finite input and rounds/clamps otherwise", () => {
  assert.equal(clampLimit(undefined, 200, 2000), 200);
  assert.equal(clampLimit(null, 50, 500), 50);
  assert.equal(clampLimit(Number.NaN, 100, 500), 100);
  assert.equal(clampLimit(Number.POSITIVE_INFINITY, 50, 500), 50);
  assert.equal(clampLimit("5", 50, 500), 50);
  assert.equal(clampLimit(0, 200, 2000), 1);
  assert.equal(clampLimit(-9, 200, 2000), 1);
  assert.equal(clampLimit(12.6, 200, 2000), 13);
  assert.equal(clampLimit(12.4, 200, 2000), 12);
  assert.equal(clampLimit(2000, 200, 2000), 2000);
  assert.equal(clampLimit(2001, 200, 2000), 2000);
  assert.equal(clampLimit(501, 50, 500), 500);
});

/* ── assertReason: both historical message shapes ───────────────────────── */

test("assertReason exposes the shared reason bounds", () => {
  assert.equal(REASON_MIN_LENGTH, 1);
  assert.equal(REASON_MAX_LENGTH, 2000);
});

test("assertReason default refuses only an over-long reason (harness/mods shape)", () => {
  assert.doesNotThrow(() => assertReason(""));
  assert.doesNotThrow(() => assertReason("x".repeat(2000)));
  assert.throws(
    () => assertReason("x".repeat(2001)),
    /reason must be at most 2000 characters \(got 2001\)/,
  );
  assert.throws(
    () => assertReason("x".repeat(2001), { label: "outcome" }),
    /outcome must be at most 2000 characters \(got 2001\)/,
  );
});

test("assertReason with minLength refuses empty and over-long alike (completion/side-effects shape)", () => {
  const ranged = (reason) => assertReason(reason, { minLength: REASON_MIN_LENGTH });
  assert.doesNotThrow(() => ranged("x"));
  assert.doesNotThrow(() => ranged("x".repeat(2000)));
  assert.throws(() => ranged(""), /reason must be 1–2000 characters \(got 0\)/);
  assert.throws(() => ranged("x".repeat(2001)), /reason must be 1–2000 characters \(got 2001\)/);
});

/* ── api-envelope: objectOr / measuredCount / optCounts ─────────────────── */

test("objectOr returns the record itself or an empty record", () => {
  const row = { a: 1 };
  assert.equal(objectOr(row), row);
  for (const value of [null, undefined, [], "x", 42, true]) {
    assert.deepEqual(objectOr(value), {}, `objectOr(${String(value)})`);
  }
});

test("measuredCount preserves zero and refuses negative or unmeasured values", () => {
  assert.equal(measuredCount(0), 0);
  assert.equal(measuredCount(3), 3);
  assert.equal(measuredCount(-1), null);
  assert.equal(measuredCount(Number.NaN), null);
  assert.equal(measuredCount(Number.POSITIVE_INFINITY), null);
  assert.equal(measuredCount("3"), null);
  assert.equal(measuredCount(null), null);
  assert.equal(measuredCount(undefined), null);
});

test("optCounts is strict: one unreadable value makes the whole table null", () => {
  assert.deepEqual(optCounts({ a: 1 }), { a: 1 });
  assert.deepEqual(optCounts({}), {});
  assert.equal(optCounts(null), null);
  assert.equal(optCounts(undefined), null);
  assert.equal(optCounts([]), null);
  assert.equal(optCounts("x"), null);
  assert.equal(optCounts({ a: 1, b: "x" }), null);
  assert.equal(optCounts({ a: Number.NaN }), null);
  assert.equal(optCounts({ a: Number.POSITIVE_INFINITY }), null);
});

test("optStrList keeps only reported strings and distinguishes a bad list", () => {
  assert.deepEqual(optStrList(["active", 3, "", null]), ["active", ""]);
  assert.deepEqual(optStrList([]), []);
  for (const value of [null, undefined, "active", {}]) {
    assert.equal(optStrList(value), null, `optStrList(${String(value)})`);
  }
});

/* ── api-envelope: asRecord / record (the consolidated null-returning reader) ── */

test("asRecord and record return the record itself or null", () => {
  const row = { a: 1 };
  assert.equal(asRecord(row), row);
  assert.equal(record(row), row);
  const empty = {};
  assert.equal(asRecord(empty), empty, "an empty object is a record");
  for (const value of [null, undefined, [], "x", 42, true, Number.NaN, () => {}]) {
    assert.equal(asRecord(value), null, `asRecord(${String(value)})`);
    assert.equal(record(value), null, `record(${String(value)})`);
  }
});

test("the consolidated clients import asRecord and keep no local copy", () => {
  const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
  const files = [
    "memory",
    "project-inspector",
    "bot-subagent-preset",
    "bot-capabilities",
    "bot-detail",
    "bot-routines",
  ];
  for (const name of files) {
    const source = read(`../../src/lib/${name}.ts`);
    assert.match(source, /from "\.\/api-envelope"/, `${name}.ts imports api-envelope`);
    assert.equal(
      /\bfunction\s+asRecord\s*\(/.test(source),
      false,
      `${name}.ts no longer defines asRecord`,
    );
    assert.equal(
      /\bconst\s+asRecord\s*=/.test(source),
      false,
      `${name}.ts no longer defines asRecord`,
    );
    assert.equal(/\bconst\s+asRow\b/.test(source), false, `${name}.ts no longer defines asRow`);
    assert.equal(
      /\bfunction\s+record\s*\(/.test(source),
      false,
      `${name}.ts no longer defines record`,
    );
  }
  const detail = read("../../src/lib/project-detail.ts");
  assert.match(
    detail,
    /from "\.\/project-inspector"/,
    "project-detail delegates wire decoding to project-inspector",
  );
  assert.doesNotMatch(detail, /\bfunction\s+asRecord\s*\(|\bconst\s+asRecord\s*=/);
});

/* ── api-envelope: optNum/optStr/optBool (slice 2 — exact-duplicate locals) ── */

test("the slice-2 clients import the canonical scalar readers and keep no exact local copy", () => {
  const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
  // Each local below was verified input-class identical to the canonical
  // strict reader (finite-check number, boolean check, string check), so the
  // consolidation deletes it rather than re-exporting it. Divergent locals are
  // deliberately absent from this list: bot-capabilities' and
  // bot-working-status's `asString` map "" to null where optStr preserves it,
  // and memory's trimmed-text readers reject whitespace-only strings.
  const expectations = [
    ["bot-capabilities", ["optNum"], [/\bconst\s+asNumber\b/]],
    [
      "bot-detail",
      ["optNum", "optStr", "optBool"],
      [/\bconst\s+asString\b/, /\bconst\s+asNumber\b/, /\bconst\s+asBool\b/],
    ],
    [
      "bot-routines",
      ["optNum", "optStr", "optBool"],
      [/\bconst\s+asString\b/, /\bconst\s+asNumber\b/, /\bconst\s+asBool\b/],
    ],
    ["bot-working-status", ["optNum", "optBool"], [/\bconst\s+asBool\b/, /\bconst\s+asCount\b/]],
    ["group-activity", ["optNum"], [/\bfunction\s+asNumber\s*\(/]],
    ["teamops", ["optNum"], [/\bconst\s+asNumber\b/, /\bconst\s+numberOrNull\b/]],
    [
      "memory",
      ["optNum", "optBool"],
      [
        /\bfunction\s+asBool\s*\(/,
        /\bfunction\s+asFiniteNumber\s*\(/,
        /\bfunction\s+asNullableNumber\s*\(/,
      ],
    ],
  ];
  for (const [name, imports, forbidden] of expectations) {
    const source = read(`../../src/lib/${name}.ts`);
    const envelopeImport = source.match(/import\s*\{([^}]*)\}\s*from\s*"\.\/api-envelope"/);
    assert.ok(envelopeImport, `${name}.ts imports api-envelope`);
    for (const imported of imports) {
      assert.match(
        envelopeImport[1],
        new RegExp(`\\b${imported}\\b`),
        `${name}.ts imports canonical ${imported}`,
      );
    }
    for (const pattern of forbidden) {
      assert.equal(pattern.test(source), false, `${name}.ts no longer defines ${pattern.source}`);
    }
  }
  // The divergent empty-string readers stay local by design (see above).
  assert.match(
    read("../../src/lib/bot-capabilities.ts"),
    /\bconst\s+asString\b/,
    "bot-capabilities keeps its empty-string-rejecting asString",
  );
  assert.match(
    read("../../src/lib/bot-working-status.ts"),
    /\bconst\s+asString\b/,
    "bot-working-status keeps its empty-string-rejecting asString",
  );
});
