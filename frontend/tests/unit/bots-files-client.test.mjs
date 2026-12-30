import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { afterEach, test } from "node:test";
import { assertRecordedApiRequest } from "./recorded-api-client-support.mjs";
import ts from "@typescript/typescript6";
import {
  installFetchTransport,
  requireStub,
  restoreFetchTransport,
} from "../support/transitive-import-stubs.mjs";

afterEach(restoreFetchTransport);

const compiled = new Map(
  ["api-client", "http", "bots", "files", "workforce"].map((name) => [
    name,
    ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
  ]),
);

function load(name, dependencies = {}, errors = []) {
  const exports = {};
  new Function("exports", "require", "process", "console", "fetch", compiled.get(name))(
    exports,
    requireStub(dependencies),
    { env: {} },
    { error: (...args) => errors.push(args) },
    () => {
      throw new Error("Raw fetch must not be used");
    },
  );
  return exports;
}

const client = load("api-client");
function fixture(respond, baseUrl = "/api") {
  const calls = [];
  const errors = [];
  const api = {
    ...client,
    GATEWAY_BASE: baseUrl,
    apiFetch: client.createApiClient({
      baseUrl,
      getCookie: () => "other=value; csrf_token=test_token-123",
      fetch: async (url, init) => {
        calls.push({ url, ...init });
        return respond(url, init);
      },
    }),
  };
  // W2: http.ts runs createApiClient, whose transport is the per-request global
  // fetch hook. Clients that still call apiFetch use the configured instance
  // above; workforce.ts goes through http.ts and needs the hook installed.
  installFetchTransport(async (url, init) => {
    calls.push({ url, ...init });
    return respond(url, init);
  });
  // http.ts builds its own configured client, so the CSRF cookie it reads must
  // be supplied here too; the assertion on X-CSRF-Token stays meaningful.
  const httpApi = {
    ...client,
    GATEWAY_BASE: baseUrl,
    createApiClient: (options = {}) =>
      client.createApiClient({
        ...options,
        getCookie: () => "other=value; csrf_token=test_token-123",
      }),
  };
  const http = load("http", { "./api-client": httpApi });
  const dependencies = { "./api-client": api, "./http": http };
  return {
    calls,
    errors,
    http,
    bots: load("bots", dependencies, errors),
    files: load("files", dependencies),
    workforce: load("workforce", dependencies),
  };
}

function shaped(kind, status = 0) {
  return (error) => {
    assert.ok(error instanceof client.ApiClientError);
    assert.equal(error.kind, kind);
    assert.equal(error.status, status);
    assert.doesNotMatch(error.message, /secret|private|Bearer/);
    return true;
  };
}

test("bots preserve normalized fleet, detail, templates and departments", async () => {
  const f = fixture((url) =>
    Response.json(
      url.includes("templates")
        ? { templates: { coder: { role: "Engineer" } } }
        : url.includes("departments")
          ? { departments: ["engineering"] }
          : url.includes("alice")
            ? { name: "alice", status: "active" }
            : { bots: [{ name: "alice", status: "active" }] },
    ),
  );
  const bots = await f.bots.fetchBots({ status: "active", department: "R&D" });
  assert.equal(bots[0].display_name, "alice");
  assert.equal(bots[0].status, "active");
  assert.deepEqual(bots[0].task_stats, {});
  assert.deepEqual(await f.bots.fetchBot("alice"), bots[0]);
  // The catalog is normalized to the BotTemplate shape the UI types require.
  // The live route keys the handle as `slug` (alpha/bots/templates.py
  // `list_templates`); an object-keyed catalog (older shape) keys it by name.
  // Fields the row did not carry are empty/null — not undefined, which would
  // render as a blank card with no way to tell "absent" from "broken".
  assert.deepEqual(await f.bots.fetchBotTemplates(), [
    {
      name: "coder",
      display: "",
      role: "Engineer",
      avatar: "",
      department: "",
      reports_to: null,
      responsibilities: [],
      capabilities: [],
    },
  ]);
  assert.deepEqual(await f.bots.fetchDepartments(), ["engineering"]);
  assertRecordedApiRequest(f.calls[0], "GET", "/api/bots?status=active&department=R%26D");
});

test("a bot row without a status normalizes to null, never 'active'", async () => {
  // A missing status used to default to "active", painting a bot nobody could
  // read as a live worker. The absence is unknown and must stay unknown.
  const f = fixture(() => Response.json({ bots: [{ name: "ghost" }] }));
  const bots = await f.bots.fetchBots();
  assert.equal(bots[0].status, null);
});

test("bot match mutation uses CSRF and credentials with encoded names", async () => {
  const f = fixture(() => new Response(null, { status: 204 }));
  assert.equal(await f.bots.touchBot("alice/bob"), undefined);
  assertRecordedApiRequest(f.calls[0], "POST", "/api/bots/alice%2Fbob/match");
});

test("bot match mutation sends a JSON content type and body", async () => {
  // D-34 regression pin: the gateway reads this POST with a JSON extractor.
  // A bodyless POST was answered 415, so the request must declare JSON and
  // carry an object body even though the match route needs no parameters.
  const f = fixture(() => Response.json({ matched: true }));
  assert.equal(await f.bots.touchBot("alice"), undefined);
  assertRecordedApiRequest(f.calls[0], "POST", "/api/bots/alice/match");
  assert.equal(f.calls[0].headers.get("Content-Type"), "application/json");
  assert.equal(String(f.calls[0].body), "{}");
});

for (const kind of ["http", "network"]) {
  test(`bot ${kind} failures reject with sanitized errors and keep honest fallbacks`, async () => {
    const f = fixture(() => {
      if (kind === "network") throw new Error("Bearer secret private diagnostics");
      return {
        ok: false,
        status: 403,
        json() {
          assert.fail("Error body must not be read");
        },
      };
    });
    // A failed roster/profile read is a failure, not an empty answer: `[]` and
    // `null` are the server's claims ("no bots", "no such bot") and only a
    // successful read may make them. fetchBot's `null` is reserved for the 404.
    await assert.rejects(() => f.bots.fetchBots(), shaped(kind, kind === "http" ? 403 : 0));
    await assert.rejects(() => f.bots.fetchBot("alice"), shaped(kind, kind === "http" ? 403 : 0));
    // The template catalog deliberately does NOT fall back to `[]`: an empty
    // catalog is a claim about the server ("listed no templates") and a failed
    // read cannot make it. The create dialog turns this rejection into a
    // visible "catalog could not be read" note instead of a silent degrade.
    await assert.rejects(() => f.bots.fetchBotTemplates(), shaped(kind, kind === "http" ? 403 : 0));
    assert.deepEqual(await f.bots.fetchDepartments(), []);
    assert.equal(await f.bots.touchBot("alice"), undefined);
    // Only fetchDepartments still degrades with a console line; the bot reads
    // now report the failure through their rejection.
    assert.equal(f.errors.length, 1);
    for (const entry of f.errors) shaped(kind, kind === "http" ? 403 : 0)(entry.at(-1));
  });
}

test("fetchBot keeps null for the one meaning it still has: no such bot (404)", async () => {
  const f = fixture(() => ({
    ok: false,
    status: 404,
    json() {
      assert.fail("Error body must not be read");
    },
  }));
  assert.equal(await f.bots.fetchBot("ghost"), null);
  // The roster read is a different question: a 404 there is a failed route,
  // not "the fleet is empty".
  await assert.rejects(() => f.bots.fetchBots(), shaped("http", 404));
});

test("upload listings preserve real envelopes and reject unreadable responses", async () => {
  const listed = fixture(() =>
    Response.json({
      files: [{ filename: "notes.txt", size_bytes: 5, content_type: "text/plain" }],
    }),
  );
  assert.deepEqual(await listed.files.listUploads("thread/1"), [
    { name: "notes.txt", size: 5, type: "text/plain" },
  ]);
  assertRecordedApiRequest(listed.calls[0], "GET", "/api/threads/thread%2F1/uploads/list");

  const backendRow = fixture(() =>
    Response.json({
      data: [{ filename: "report.md", bytes: 4096, content_type: "text/markdown" }],
    }),
  );
  assert.deepEqual(await backendRow.files.listUploads("thread/1"), [
    { name: "report.md", size: 4096, type: "text/markdown" },
  ]);

  const unreadable = fixture(() => Response.json({ detail: "broken" }));
  await assert.rejects(unreadable.files.listUploads("thread/1"), /unreadable upload list/);
});

test("file uploads send JSON bodies and normalize envelopes", async () => {
  const file = new File(["hello"], "notes.txt", { type: "text/plain" });
  for (const payload of [
    { filename: "notes.txt", bytes: 5, content_type: "text/plain" }, // bare row
    { files: [{ filename: "notes.txt", bytes: "5", content_type: "text/plain" }] },
  ]) {
    const f = fixture((url) =>
      url.endsWith("/uploads/limits")
        ? Response.json({
            max_bytes: 16 * 1024 * 1024,
            max_files: 32,
            allowed_types: ["text/plain"],
          })
        : url.endsWith("/uploads/list")
          ? Response.json({ data: [] })
          : Response.json(payload),
    );
    assert.deepEqual(await f.files.uploadFiles("thread/1", [file]), [
      { name: "notes.txt", size: 5, type: "text/plain" },
    ]);
    assertRecordedApiRequest(f.calls[0], "GET", "/api/threads/thread%2F1/uploads/limits");
    assertRecordedApiRequest(f.calls[1], "GET", "/api/threads/thread%2F1/uploads/list");
    assertRecordedApiRequest(f.calls[2], "POST", "/api/threads/thread%2F1/uploads");
    assert.equal(f.calls[2].headers.get("Content-Type"), "application/json");
    // The route accepts a JSON object, not multipart FormData.
    const body = JSON.parse(String(f.calls[2].body));
    assert.equal(body.filename, "notes.txt");
    assert.equal(body.content, "hello");
    assert.equal(body.content_type, "text/plain");
  }
});

test("file upload preflight rejects oversized, unsupported and excessive batches before reading files", async () => {
  const f = fixture((url) =>
    url.endsWith("/uploads/limits")
      ? Response.json({ max_bytes: 4, max_files: 2, allowed_types: ["text/plain"] })
      : url.endsWith("/uploads/list")
        ? Response.json({ data: [] })
        : assert.fail("An invalid upload must not be posted"),
  );
  const unreadFile = (name, size, type) => ({
    name,
    size,
    type,
    text() {
      assert.fail("Rejected files must not be read into memory");
    },
  });

  await assert.rejects(
    f.files.uploadFiles("thread/1", [unreadFile("large.txt", 5, "text/plain")]),
    /larger than the 4-byte upload limit/,
  );
  await assert.rejects(
    f.files.uploadFiles("thread/1", [unreadFile("image.png", 1, "image/png")]),
    /unsupported file type/,
  );
  await assert.rejects(
    f.files.uploadFiles("thread/1", [
      unreadFile("one.txt", 1, "text/plain"),
      unreadFile("two.txt", 1, "text/plain"),
      unreadFile("three.txt", 1, "text/plain"),
    ]),
    /at most 2 uploads/,
  );
  assert.equal(f.calls.filter((call) => call.method === "POST").length, 0);
  assert.equal(f.calls.filter((call) => call.url.endsWith("/uploads/limits")).length, 3);
});

test("upload preflight preserves the API error shape when the existing list cannot be read", async () => {
  const f = fixture((url) =>
    url.endsWith("/uploads/limits")
      ? Response.json({ max_bytes: 4, max_files: 2, allowed_types: ["text/plain"] })
      : {
          ok: false,
          status: 503,
          json() {
            assert.fail("Error body must not be read");
          },
        },
  );
  await assert.rejects(
    f.files.uploadFiles("thread/1", [new File(["x"], "notes.txt", { type: "text/plain" })]),
    shaped("http", 503),
  );
  assert.equal(f.calls.filter((call) => call.method === "POST").length, 0);
});

test("artifact preview uses a relative route with a configured base and preserves text and URLs", async () => {
  const f = fixture(
    () => new Response("hello", { headers: { "Content-Type": "text/plain" } }),
    "/custom/api",
  );
  assert.equal(await f.files.previewArtifact("thread/1", "/folder/a b.txt"), "hello");
  assertRecordedApiRequest(
    f.calls[0],
    "GET",
    "/custom/api/threads/thread%2F1/artifacts/folder/a%20b.txt",
  );
  assert.equal(
    f.files.artifactUrl("thread/1", "/folder/a b.txt", true),
    `${f.calls[0].url}?download=true`,
  );
});

for (const method of ["uploadFiles", "previewArtifact"]) {
  test(`${method} shapes HTTP, network and unreadable-response errors`, async () => {
    const args =
      method === "uploadFiles"
        ? ["thread", [new File(["x"], "x.txt", { type: "text/plain" })]]
        : ["thread", "notes.txt"];
    const http = fixture(() => ({
      ok: false,
      status: 500,
      json() {
        assert.fail("Error body must not be read");
      },
    }));
    await assert.rejects(http.files[method](...args), shaped("http", 500));
    const network = fixture(() => {
      throw new Error("Bearer secret private diagnostics");
    });
    await assert.rejects(network.files[method](...args), shaped("network"));
    const response = fixture(() =>
      method === "uploadFiles"
        ? {
            ok: true,
            json: async () => {
              throw new Error("secret JSON");
            },
          }
        : new Response(
            new ReadableStream({
              pull() {
                throw new Error("secret body");
              },
            }),
          ),
    );
    await assert.rejects(response.files[method](...args), shaped("response"));
  });
}

test("artifact preview retains binary and size limits", async () => {
  const binary = fixture(
    () => new Response("binary", { headers: { "Content-Type": "application/octet-stream" } }),
  );
  await assert.rejects(binary.files.previewArtifact("thread", "image.png"), /Binary file/);
  const large = fixture(() => new Response("x".repeat(200001)));
  await assert.rejects(large.files.previewArtifact("thread", "notes.txt"), /too large/);
});

test("artifact preview cancels an oversized stream at its byte limit", async () => {
  let pulls = 0;
  let cancelled = false;
  const chunkCount = 32;
  const chunk = new TextEncoder().encode("x".repeat(16 * 1024));
  const f = fixture(
    () =>
      new Response(
        new ReadableStream({
          pull(controller) {
            if (pulls >= chunkCount) {
              controller.close();
              return;
            }
            pulls += 1;
            controller.enqueue(chunk);
          },
          cancel() {
            cancelled = true;
          },
        }),
      ),
  );

  await assert.rejects(f.files.previewArtifact("thread", "notes.txt"), /too large/);
  assert.equal(cancelled, true, "oversized downloads should stop consuming network and memory");
  assert.ok(pulls < chunkCount, "preview must stop before reading the full artifact");
});

test("artifact preview cancels a response whose declared size is already too large", async () => {
  let cancelled = false;
  const f = fixture(
    () =>
      new Response(
        new ReadableStream({
          cancel() {
            cancelled = true;
          },
        }),
        { headers: { "Content-Length": "200001" } },
      ),
  );

  await assert.rejects(f.files.previewArtifact("thread", "notes.txt"), /too large/);
  assert.equal(cancelled, true, "early rejection should release the response body");
});

test("workforce already uses the unified client through http and preserves response shapes", async () => {
  const member = { bot_name: "alice", project_id: "project/1", role_in_project: "worker" };
  const f = fixture((_url, init) =>
    Response.json(init.method === "POST" ? member : { members: [member] }),
  );
  assert.deepEqual(await f.workforce.fetchPresence("project/1"), [member]);
  assert.deepEqual(await f.workforce.joinProject("project/1", "alice"), member);
  assertRecordedApiRequest(f.calls[0], "GET", "/api/projects/project%2F1/presence");
  assertRecordedApiRequest(f.calls[1], "POST", "/api/projects/project%2F1/join");
  assert.deepEqual(JSON.parse(f.calls[1].body), { bot_name: "alice", role_in_project: "worker" });
});
