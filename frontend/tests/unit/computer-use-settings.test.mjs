import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

/*
 * Computer-use settings honesty (`lib/computer-use-settings.ts`): the panel may
 * only claim the capability the capability report actually marks available, may
 * only name the `native` backend when an available row names it, and shows the
 * server's own detail/note text verbatim. An absent or malformed report claims
 * nothing at all.
 */

const { computerUseOptions } = await import(moduleUrl("computer-use-settings"));

const row = (fields = {}) => ({ capability: "computer_use", tier: "T1", ...fields });
const report = (rows) => ({ rows, voice: { enabled: false }, note: "" });
const NOTHING = { enabled: false, backend: null, platformNote: "", model: null };

test("an available native row is summarized with the server's note and model verbatim", () => {
  const detail = "Windows 10+: UIA tree, PrintWindow capture, SendInput fallback";
  const options = computerUseOptions(
    report([row({ status: "available", engine: "native", detail, model: "ui-tars-1.5-7b" })]),
  );
  assert.deepEqual(options, {
    enabled: true,
    backend: "native",
    platformNote: detail,
    model: "ui-tars-1.5-7b",
  });
});

test("a backend field is read when the row has no engine", () => {
  const options = computerUseOptions(report([row({ status: "available", backend: "native" })]));
  assert.equal(options.enabled, true);
  assert.equal(options.backend, "native");
});

test("a native backend field never overrides a non-native engine", () => {
  const options = computerUseOptions(
    report([row({ status: "available", engine: "fake", backend: "native" })]),
  );
  assert.equal(options.enabled, true);
  assert.equal(options.backend, null);
});

test("an unrecognized backend name is never claimed as native", () => {
  for (const engine of ["fake", "remote", "NATIVE", ""]) {
    const options = computerUseOptions(report([row({ status: "available", engine })]));
    assert.equal(options.enabled, true, engine);
    assert.equal(options.backend, null, engine);
  }
});

test("no status other than available is claimed, and the note survives", () => {
  for (const status of [
    "not_installed",
    "not_configured",
    "probe_failed",
    "skipped_no_provider",
    "unknown_state",
    "",
  ]) {
    const detail = `computer_use ${status}`;
    const options = computerUseOptions(
      report([row({ status, engine: "native", detail, model: "ui-tars-1.5-7b" })]),
    );
    assert.deepEqual(
      options,
      {
        enabled: false,
        backend: null,
        platformNote: detail,
        model: null,
      },
      status,
    );
  }
});

test("an available row that reports nothing else enables the capability and claims nothing more", () => {
  assert.deepEqual(computerUseOptions(report([row({ status: "available" })])), {
    enabled: true,
    backend: null,
    platformNote: "",
    model: null,
  });
});

test("a non-computer_use row is never read as the computer-use capability", () => {
  const ocr = {
    capability: "ocr",
    tier: "T0",
    engine: "native",
    status: "available",
    detail: "ocr detail",
    model: "some-model",
  };
  assert.deepEqual(computerUseOptions(report([ocr])), NOTHING);
});

test("the first computer_use row wins", () => {
  const options = computerUseOptions(
    report([
      row({ status: "not_installed", detail: "first" }),
      row({ status: "available", engine: "native", detail: "second", model: "m" }),
    ]),
  );
  assert.equal(options.enabled, false);
  assert.equal(options.backend, null);
  assert.equal(options.platformNote, "first");
  assert.equal(options.model, null);
});

test("detail wins over note, and note is read when detail is absent", () => {
  assert.equal(
    computerUseOptions(report([row({ status: "available", detail: "detail", note: "note" })]))
      .platformNote,
    "detail",
  );
  assert.equal(
    computerUseOptions(
      report([row({ status: "not_configured", note: "set tools.computer_use.binary" })]),
    ).platformNote,
    "set tools.computer_use.binary",
  );
});

test("a non-string detail is not rewritten into a note", () => {
  assert.equal(
    computerUseOptions(report([row({ status: "available", detail: 7, note: "note" })]))
      .platformNote,
    "note",
  );
  assert.equal(
    computerUseOptions(report([row({ status: "available", detail: 7 })])).platformNote,
    "",
  );
});

test("the platform note is never trimmed or rewritten", () => {
  const detail = "  Wayland: capture through the portal only\n";
  assert.equal(
    computerUseOptions(report([row({ status: "not_installed", detail })])).platformNote,
    detail,
  );
});

test("the model is only claimed as a non-empty string on an available row", () => {
  const model = (fields) =>
    computerUseOptions(report([row({ status: "available", ...fields })])).model;
  assert.equal(model({ model: "ui-tars-1.5-7b" }), "ui-tars-1.5-7b");
  assert.equal(model({ model: "" }), null);
  assert.equal(model({ model: 7 }), null);
  assert.equal(model({}), null);
});

test("an absent or malformed report claims nothing", () => {
  const malformed = [
    undefined,
    null,
    {},
    { rows: "nope" },
    { rows: null },
    { rows: [] },
    { rows: [null, 42, "computer_use", { capability: 7, status: "available" }] },
    { rows: [{ capability: "computer_use" }] },
    { rows: [{ capability: "computer_use", status: 1, detail: 7, model: 9 }] },
  ];
  for (const input of malformed) {
    assert.deepEqual(computerUseOptions(input), NOTHING, JSON.stringify(input));
  }
});
