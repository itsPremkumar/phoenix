// model-catalog-default.test.mjs — the model catalog must carry the
// Gateway's own default model, not drop it.
//
// `GET /api/models` (the catalog plugin) answers `default_model` at the top
// level and `default: true` on the matching row. The mapper kept neither, so
// no view could mark or preselect the model the Gateway is actually
// configured to use. Pure Node test: the real api.ts with only its
// ./api-client import swapped for a queue-backed stub.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";
import { CONFIGURED_FETCH_WITH_TIMEOUT_STUB } from "../support/transitive-import-stubs.mjs";

const apiClientStub = `
export class ApiClientError extends Error {
  constructor(kind, status = 0, detail = null) {
    super(kind === "http"
      ? \`Request failed (HTTP \${status}).\${detail ? \` \${detail}\` : ""}\`
      : "The request could not be completed.");
    this.name = "ApiClientError";
    this.kind = kind;
    this.status = status;
    this.detail = detail;
  }
}
let queue = [];
export function setResponses(responses) { queue = [...responses]; }
export async function apiFetch(_path, _init) {
  const r = queue.length > 0 ? queue.shift() : undefined;
  if (!r) throw new Error("no canned response queued for " + _path);
  if (r.error) throw r.error;
  return new Response(JSON.stringify(r.body ?? {}), {
    status: r.status ?? 200,
    headers: { "Content-Type": "application/json" },
  });
}
${CONFIGURED_FETCH_WITH_TIMEOUT_STUB}
`;
const apiClientUrl = stubUrl(apiClientStub);
const api = await import(moduleUrl("api", { stubs: { "./api-client": apiClientUrl } }));
const { setResponses } = await import(apiClientUrl);

test("the catalog keeps the Gateway's configured default model", async () => {
  setResponses([
    {
      body: {
        default_model: "phoenix-default",
        models: [
          { id: "phoenix-default", name: "Phoenix Default", provider: "p" },
          { id: "other", name: "Other", provider: "p" },
        ],
      },
    },
  ]);
  const catalog = await api.fetchModelCatalog();
  assert.equal(catalog.defaultModel, "phoenix-default");
  assert.equal(catalog.models[0].default, true, "the configured default row must be marked");
  assert.equal(catalog.models[1].default, false, "every other row must not be marked");
});

test("the row's own default flag is honoured when the top-level id is absent", async () => {
  setResponses([
    {
      body: {
        models: [
          { id: "a", default: true },
          { id: "b", default: false },
          { id: "c" },
        ],
      },
    },
  ]);
  const catalog = await api.fetchModelCatalog();
  assert.equal(catalog.defaultModel, null, "no id was declared, so none is invented");
  assert.equal(catalog.models[0].default, true);
  assert.equal(catalog.models[1].default, false);
  assert.equal(catalog.models[2].default, false, "an unreported row is not the default");
});

test("a row that reports no default falls back to the top-level id", async () => {
  setResponses([{ body: { default_model: "b", models: [{ id: "a" }, { id: "b" }] } }]);
  const catalog = await api.fetchModelCatalog();
  assert.equal(catalog.models[0].default, false);
  assert.equal(catalog.models[1].default, true);
});

test("a failed read claims no default at all", async () => {
  setResponses([{ error: new Error("gateway down") }]);
  const catalog = await api.fetchModelCatalog();
  assert.equal(catalog.defaultModel, null);
  assert.deepEqual(catalog.models, []);
});

test("the model menu marks the Gateway default on its row", () => {
  // The row flag has to reach a list an operator reads, not just the type.
  const menu = readFileSync(new URL("../../src/components/ModelMenu.tsx", import.meta.url), "utf8");
  assert.match(menu, /"default" in model && model\.default === true/);
  assert.match(menu, /isGatewayDefault\(m\)/);
  assert.match(menu, /The Gateway's configured default model/);
});
