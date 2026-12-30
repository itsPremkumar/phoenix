// project-scope.test.mjs - pins for the durable project/conversation link (D-26).
//
// Switching an existing conversation into a project used to be client-side
// only: the chip counted a chat the server had never associated and a reload
// dropped it. The server keeps the association in the thread's `workspace`
// (the project folder), so the client half is:
//  * admitting a new conversation with that workspace, and
//  * reading the project id the thread list resolves from it.
//
// Pure Node test: api.ts is transpiled and loaded through the shared CommonJS
// harness with its transport stubbed - no server, no browser.
import assert from "node:assert/strict";
import test from "node:test";
import { commonJsModule } from "../support/test-modules.mjs";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const requests = [];
let fetchHandler = async () => {
  throw new Error("no fetch response configured");
};

const apiClient = {
  async apiFetch(path, init) {
    requests.push({ path, init });
    return {
      ok: true,
      json: async () => ({ thread_id: "thr_new" }),
      clone() {
        return this;
      },
    };
  },
  ApiClientError: class ApiClientError extends Error {
    constructor(kind, status, detail) {
      super(detail || kind);
      this.kind = kind;
      this.status = status;
    }
  },
  configuredFetchWithTimeout:
    () =>
    (...args) =>
      fetchHandler(...args),
};

const api = commonJsModule("api", {
  require: (specifier) => {
    if (specifier === "./api-client") return apiClient;
    if (specifier === "./sse-reducer") return { honestToolStatus: () => "unknown" };
    if (specifier === "./reasoning-effort") return { FALLBACK_LADDER: [] };
    if (specifier === "./api-envelope") return stubModuleExports("./api-envelope");
    throw new Error(`unexpected import ${specifier}`);
  },
});

test("createThread sends the project workspace the server records", async () => {
  requests.length = 0;
  const id = await api.createThread("Chat", {
    botName: "sage",
    projectId: "prj_1",
    workspace: "C:/work/demo",
  });
  assert.equal(id, "thr_new");
  assert.equal(requests.length, 1);
  assert.equal(requests[0].path, "/threads");
  const body = JSON.parse(requests[0].init.body);
  assert.equal(body.project_id, "prj_1");
  assert.equal(body.workspace, "C:/work/demo");
  assert.equal(body.metadata.title, "Chat");
  assert.equal(body.assistant_id, "sage");
});

test("createThread omits a workspace it was not given", async () => {
  requests.length = 0;
  await api.createThread("Chat", { projectId: "prj_1" });
  const body = JSON.parse(requests[0].init.body);
  assert.equal(body.project_id, "prj_1");
  assert.equal(Object.hasOwn(body, "workspace"), false);
});

test("a thread row's server project id survives into the client thread", async () => {
  fetchHandler = async () => ({
    ok: true,
    json: async () => ({
      data: [
        {
          id: "thr_1",
          title: "Moved",
          workspace: "C:/work/demo",
          project_id: "prj_1",
          created_at: "",
          updated_at: "",
        },
        { id: "thr_2", title: "Standalone", workspace: null, created_at: "", updated_at: "" },
      ],
      has_more: false,
    }),
  });
  const result = await api.fetchThreadsResult();
  assert.equal(result.ok, true);
  assert.equal(result.value[0].projectId, "prj_1");
  // An unreported project stays unreported: no invented association.
  assert.equal(result.value[1].projectId, undefined);
});
