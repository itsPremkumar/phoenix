import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import {
  FILE_PROOF,
  TOOL_REFUSED,
  TOOL_VERIFIED,
  WAITING_MARKER,
} from "../../../scripts/scripted-provider.mjs";

function fixture() {
  const path = process.env.PHOENIX_E2E_FIXTURE_PATH;
  if (!path) throw new Error("Run with the isolated runtime global setup");
  const value = JSON.parse(readFileSync(path, "utf8"));
  if (
    value.schema_version !== 2 ||
    value.operator_datastore_used !== false ||
    !value.binary.endsWith(
      process.platform === "win32" ? "phoenix-verification.exe" : "phoenix-verification",
    ) ||
    value.frontend_url !== value.api_url ||
    value.frontend_artifact?.builder !== "vite" ||
    !value.frontend_artifact?.dist.startsWith(".verification/verify-")
  )
    throw new Error("Not an owned verification fixture");
  return value;
}

async function nativeJson(request, path) {
  const owned = fixture();
  const response = await request.get(`${owned.api_url}/api${path}`, {
    timeout: 20000,
  });
  expect(response.ok(), `isolated native read ${path}: HTTP ${response.status()}`).toBe(true);
  return response.json();
}

async function openWorkspace(page, account = fixture().account) {
  await page.goto(fixture().frontend_url, { waitUntil: "domcontentloaded" });
  const email = page.getByLabel("Email", { exact: true });
  const start = page.getByRole("button", { name: "Start standalone conversation", exact: true });
  await expect(email.or(start).first()).toBeVisible();
  if (await email.isVisible()) {
    await email.fill(account.email);
    await page.getByLabel("Password", { exact: true }).fill(account.password);
    await page.getByRole("button", { name: /^(Create account and sign in|Sign in)$/ }).click();
  }
  await expect(start).toBeVisible();
}

async function startPrompt(page, prompt) {
  const before = new Set(
    (await nativeJson(page.request, "/threads")).data.map((thread) => thread.id),
  );
  await page.getByRole("button", { name: "Start standalone conversation", exact: true }).click();
  await page.getByRole("textbox", { name: "Message the agent", exact: true }).fill(prompt);
  const [response] = await Promise.all([
    page.waitForResponse(
      (response) =>
        response.request().method() === "POST" &&
        /\/api\/threads\/thr_[^/]+\/runs\/stream$/.test(new URL(response.url()).pathname),
    ),
    page.getByRole("button", { name: "Send message", exact: true }).click(),
  ]);
  expect(response.status()).toBe(200);
  const threadId = /\/threads\/(thr_[^/]+)\//.exec(new URL(response.url()).pathname)[1];
  expect(
    before.has(threadId),
    "starting a new conversation must not append to an earlier selected thread",
  ).toBe(false);
  return threadId;
}

async function openSavedThread(page, threadId) {
  const conversation = page
    .getByRole("region", { name: "Standalone conversations" })
    .locator(`button[data-thread-id="${threadId}"]`);
  await expect(conversation).toBeVisible();
  await conversation.click();
}

async function submit(page, prompt) {
  const threadId = await startPrompt(page, prompt);
  // The expected marker does not occur in the submitted prompt. A user bubble
  // must not count as a successful provider answer.
  await expect(
    page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Send message", exact: true })).toBeVisible();
  return threadId;
}

async function waitingApproval(page, threadId) {
  await expect
    .poll(
      async () =>
        (await nativeJson(page.request, "/approvals")).data.filter(
          (row) => row.thread_id === threadId,
        ).length,
    )
    .toBe(1);
  return (await nativeJson(page.request, "/approvals")).data.find(
    (row) => row.thread_id === threadId,
  );
}

async function reviewApproval(page, approval) {
  const review = page.getByRole("link", { name: "Review approval", exact: true });
  if (await review.isVisible()) {
    await review.click();
  } else {
    await page.goto(`${fixture().frontend_url}/?view=utilities`, { waitUntil: "domcontentloaded" });
    await page.getByRole("button", { name: "Approvals", exact: true }).click();
  }
  const row = page.locator(`[data-approval-id="${approval.id}"]`);
  await expect(row).toBeVisible();
  return row;
}

async function controllerJson(request, action, method = "GET") {
  const owned = fixture();
  const response = await request.fetch(`${owned.control_url}/${action}`, {
    method,
    headers: { authorization: `Bearer ${owned.control_token}` },
    timeout: 90000,
  });
  expect(response.ok()).toBe(true);
  return response.json();
}

test.describe("isolated scripted-provider runtime", () => {
  test("default chat reaches the model, authoritative usage, and fresh-browser persisted history", async ({
    page,
    browser,
  }) => {
    const _owned = fixture();
    const drafts = [];
    page.on("request", (request) => {
      if (/\/api\/threads\/(?:local-|new-)/.test(request.url()))
        drafts.push(new URL(request.url()).pathname);
    });
    await openWorkspace(page);
    const prompt =
      "Isolated browser chat: respond briefly with your configured model and do not use tools.";
    const threadId = await submit(page, prompt);
    const messages = await nativeJson(page.request, `/threads/${threadId}/messages`);
    const runs = await nativeJson(page.request, `/threads/${threadId}/runs`);
    const usage = await nativeJson(page.request, `/threads/${threadId}/token-usage`);
    expect(
      messages.data.some(
        (message) =>
          message.role === "assistant" &&
          message.parts.some((part) => part.text === "PHOENIX_ISOLATED_OK"),
      ),
    ).toBe(true);
    expect(runs.data).toHaveLength(1);
    expect(runs.data[0]).toMatchObject({
      model: "fixture-model",
      state: "completed",
      tokens_in: 20,
      tokens_out: 8,
    });
    expect(usage).toMatchObject({ runs: 1, tokens_in: 20, tokens_out: 8, steps: 1 });
    const relayedUsage = await page.evaluate(async (id) => {
      const response = await globalThis.__phoenixFetch__(`/api/threads/${id}/token-usage`);
      return { status: response.status, body: await response.json() };
    }, threadId);
    expect(relayedUsage).toMatchObject({
      status: 200,
      body: { total_input_tokens: 20, total_output_tokens: 8, total_tokens: 28 },
    });
    expect(drafts).toEqual([]);

    await page.reload({ waitUntil: "domcontentloaded" });
    await openSavedThread(page, threadId);
    await expect(
      page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" }),
    ).toBeVisible();

    const freshContext = await browser.newContext();
    try {
      const freshPage = await freshContext.newPage();
      await openWorkspace(freshPage);
      await openSavedThread(freshPage, threadId);
      await expect(
        freshPage.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" }),
      ).toBeVisible();
    } finally {
      await freshContext.close();
    }
  });

  test("voice obtains a one-use ticket for this backend and reports unavailable speech engines honestly", async ({
    page,
    request,
  }) => {
    const owned = fixture();
    const sessions = [];
    const reports = new Map();
    const sockets = [];
    page.on("response", async (response) => {
      if (new URL(response.url()).pathname === "/api/multimodal/voice/session" && response.ok()) {
        try {
          sessions.push(await response.json());
        } catch {
          /* A cancelled StrictMode request is not an issued session. */
        }
      }
    });
    page.on("websocket", (socket) => {
      sockets.push(socket.url());
      socket.on("framereceived", (frame) => {
        if (typeof frame.payload !== "string") return;
        try {
          const value = JSON.parse(frame.payload);
          if (value.type === "capabilities") reports.set(socket.url(), value.data);
        } catch {
          /* Non-JSON frames are not capability evidence. */
        }
      });
    });
    await openWorkspace(page);
    await expect
      .poll(() => sessions.some((session) => reports.has(session.websocket_url)), {
        message: "The authenticated voice socket must receive the backend capability report",
      })
      .toBe(true);
    const issued = sessions.find((session) => reports.has(session.websocket_url));
    const capabilities = reports.get(issued.websocket_url);
    expect(new URL(issued.websocket_url).origin).toBe(owned.api_url.replace(/^http/, "ws"));
    expect(
      sockets.every((url) => new URL(url).origin === owned.api_url.replace(/^http/, "ws")),
    ).toBe(true);
    expect(issued.websocket_url).not.toContain(owned.api_token);
    expect(
      capabilities.rows.some((row) => row.capability === "stt" && row.status === "available"),
    ).toBe(false);
    await expect(page.getByTestId("voice-realtime-toggle")).toBeDisabled();
    await expect(page.getByTestId("voice-realtime-toggle")).toHaveAttribute(
      "title",
      /real-time voice unavailable/,
    );

    const unauthorized = await request.post(`${owned.api_url}/api/multimodal/voice/session`, {
      data: { origin: owned.frontend_url },
    });
    expect(unauthorized.status()).toBe(401);
    const replay = await page.evaluate(
      (url) =>
        new Promise((done) => {
          const socket = new WebSocket(url);
          const timeout = setTimeout(() => {
            socket.close();
            done("timeout");
          }, 10000);
          socket.onopen = () => {
            clearTimeout(timeout);
            socket.close();
            done("opened");
          };
          socket.onerror = () => {
            clearTimeout(timeout);
            done("rejected");
          };
        }),
      issued.websocket_url,
    );
    expect(replay).toBe("rejected");
  });

  test("owned-backend restart preserves canonical messages, runs, and accounting", async ({
    page,
    request,
  }) => {
    const owned = fixture();
    await openWorkspace(page);
    const prompt =
      "Isolated restart chat: answer briefly using your configured model, without tools.";
    const threadId = await submit(page, prompt);
    const before = {
      messages: await nativeJson(page.request, `/threads/${threadId}/messages`),
      runs: await nativeJson(page.request, `/threads/${threadId}/runs`),
      usage: await nativeJson(page.request, `/threads/${threadId}/token-usage`),
    };
    const restarted = await request.post(`${owned.control_url}/restart`, {
      headers: { authorization: `Bearer ${owned.control_token}` },
      timeout: 90000,
    });
    expect(restarted.status()).toBe(200);
    expect((await restarted.json()).restarted).toBe(true);
    expect(fixture().backend_pid).not.toBe(owned.backend_pid);
    expect(await nativeJson(page.request, `/threads/${threadId}/messages`)).toEqual(
      before.messages,
    );
    expect(await nativeJson(page.request, `/threads/${threadId}/runs`)).toEqual(before.runs);
    expect(await nativeJson(page.request, `/threads/${threadId}/token-usage`)).toEqual(
      before.usage,
    );
    await page.reload({ waitUntil: "domcontentloaded" });
    await openSavedThread(page, threadId);
    await expect(
      page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" }),
    ).toBeVisible();
  });

  test("same-origin assets, private API authentication, and concurrent connections are functional", async ({
    page,
    request,
  }, testInfo) => {
    const owned = fixture();
    const anonymous = await request.get(`${owned.api_url}/api/models`);
    expect(anonymous.status()).toBe(401);
    const missingApi = await request.get(`${owned.api_url}/api/not-a-real-route`);
    expect(missingApi.status()).toBe(404);
    expect(await missingApi.text()).not.toContain("<html");
    const missingAsset = await request.get(`${owned.api_url}/assets/not-a-real-chunk.js`);
    expect(missingAsset.status()).toBe(404);
    const started = Date.now();
    await Promise.all(
      Array.from({ length: 12 }, async () => {
        const response = await request.get(`${owned.api_url}/api/live`, {
          headers: { connection: "close" },
        });
        expect(response.status()).toBe(200);
        expect(await response.json()).toMatchObject({ status: "ok" });
      }),
    );
    const duration = Date.now() - started;
    await testInfo.attach("concurrent-connections.json", {
      body: JSON.stringify({ connections: 12, duration_ms: duration }),
      contentType: "application/json",
    });
    expect(duration, "new connections must not each rebuild the full route table").toBeLessThan(
      5000,
    );
    const leaked = [];
    page.on("request", (outgoing) => {
      if (outgoing.headers().authorization?.includes(owned.api_token))
        leaked.push("machine authorization header");
      if (/\/api\/api\//.test(new URL(outgoing.url()).pathname))
        leaked.push("duplicated API prefix");
    });
    await openWorkspace(page);
    expect(leaked).toEqual([]);
    const sessionCookies = (await page.context().cookies()).filter(
      (cookie) => cookie.name === "phoenix_session",
    );
    expect(sessionCookies).toHaveLength(1);
    expect(sessionCookies[0].httpOnly).toBe(true);
    expect(await page.evaluate(() => document.cookie)).not.toContain("phoenix_session");
    const session = await nativeJson(page.request, "/v1/auth/me");
    expect(session).toMatchObject({
      authenticated: true,
      kind: "session",
      email: owned.account.email,
    });
  });

  test("sign-out and account switching preserve archives without showing another owner's history", async ({
    page,
    request,
  }) => {
    const owned = fixture();
    await openWorkspace(page);
    const prompt = "Private owner archive: provide a brief response using the configured model.";
    const threadId = await submit(page, prompt);
    const owner = await nativeJson(page.request, "/v1/auth/me");
    const priorCookie = (await page.context().cookies()).find(
      (cookie) => cookie.name === "phoenix_session",
    );
    const viewer = { email: "viewer@phoenix.fixture", password: "Isolated-Viewer-2026!" };
    const registered = await request.post(`${owned.api_url}/api/v1/auth/register`, {
      data: viewer,
    });
    expect(registered.status()).toBe(200);
    await page.getByRole("button", { name: /Operator profile/ }).click();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "Sign in to Phoenix", exact: true }),
    ).toBeVisible();
    const revoked = await request.get(`${owned.api_url}/api/v1/auth/me`, {
      headers: { cookie: `phoenix_session=${priorCookie.value}` },
    });
    expect(revoked.status()).toBe(401);
    await openWorkspace(page, viewer);
    const stranger = await nativeJson(page.request, "/v1/auth/me");
    expect(stranger.id).not.toBe(owner.id);
    const forbidden = await page.request.get(`${owned.api_url}/api/threads/${threadId}/messages`);
    expect(forbidden.status()).toBe(403);
    const conversations = page.getByRole("region", { name: "Standalone conversations" });
    await expect(conversations.locator(`button[data-thread-id="${threadId}"]`)).toHaveCount(0);
    // The archive is no longer just a database name: each owner's database
    // must actually hold a bounded `archive` record for the saved thread.
    const archives = await page.evaluate(
      async ([ownerId, strangerId]) => {
        const read = (name) =>
          new Promise((resolve, reject) => {
            const request = indexedDB.open(name);
            request.onsuccess = () => {
              const db = request.result;
              const all = db.transaction("archive", "readonly").objectStore("archive").getAll();
              all.onsuccess = () => resolve(all.result.map((row) => row.threadId));
              all.onerror = () => reject(all.error);
            };
            request.onerror = () => reject(request.error);
          });
        return {
          names: (await indexedDB.databases()).map((database) => database.name),
          ownerThreads: await read(`alpha-chat-history.${ownerId}`),
          strangerThreads: await read(`alpha-chat-history.${strangerId}`),
        };
      },
      [owner.id, stranger.id],
    );
    expect(archives.names).toContain(`alpha-chat-history.${owner.id}`);
    expect(archives.names).toContain(`alpha-chat-history.${stranger.id}`);
    expect(archives.ownerThreads).toContain(threadId);
    expect(archives.strangerThreads).not.toContain(threadId);
    expect(archives.ownerThreads.length).toBeLessThanOrEqual(200);
    await page.getByRole("button", { name: /Operator profile/ }).click();
    await page.getByRole("button", { name: "Sign out", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "Sign in to Phoenix", exact: true }),
    ).toBeVisible();
    await openWorkspace(page);
    await openSavedThread(page, threadId);
    await expect(
      page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" }),
    ).toBeVisible();
  });

  test("a governed write waits for approval, remains resumable, and records real file/read evidence", async ({
    page,
    request,
  }, testInfo) => {
    const owned = fixture();
    await openWorkspace(page);
    const threadId = await startPrompt(
      page,
      "[fixture:tool] Create and read the isolated proof using governed filesystem tools.",
    );
    const approval = await waitingApproval(page, threadId);
    const proof = join(owned.workspace, "e2e-proof.txt");
    expect(existsSync(proof)).toBe(false);
    const pendingCard = page
      .getByRole("log", { name: "Conversation transcript" })
      .locator(`[data-file-block][data-tool-id="${approval.call_id}"]`);
    await expect(pendingCard).toBeVisible();
    await expect(pendingCard).not.toContainText("Wrote file");
    await expect(page.locator(`[data-approval-pause="${approval.id}"]`)).toBeVisible();
    const review = await reviewApproval(page, approval);
    await expect(review.getByRole("button", { name: "Resume run", exact: true })).toBeDisabled();
    await review.getByRole("button", { name: "Allow once", exact: true }).click();
    await expect(review.getByRole("button", { name: "Resume run", exact: true })).toBeEnabled();
    expect(existsSync(proof)).toBe(false, "saving a decision must not execute the tool");
    expect(
      (await nativeJson(page.request, "/approvals")).data.some((row) => row.id === approval.id),
    ).toBe(false);
    expect(
      (await nativeJson(page.request, "/approvals/review")).data.some(
        (row) => row.id === approval.id && row.state === "approved",
      ),
    ).toBe(true);
    const owner = await nativeJson(page.request, "/v1/auth/me");
    const decision = await nativeJson(page.request, `/approvals/${approval.id}`);
    expect(decision.actor).toBe(owner.id);
    const [resumed] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === `/api/approvals/${approval.id}/resume` &&
          response.request().method() === "POST",
      ),
      review.getByRole("button", { name: "Resume run", exact: true }).click(),
    ]);
    expect(resumed.status(), await resumed.text()).toBe(200);
    await expect
      .poll(async () => (await nativeJson(page.request, `/runs/${approval.run_id}`)).state)
      .toBe("completed");
    expect(readFileSync(proof, "utf8")).toBe(FILE_PROOF);
    const ledger = await nativeJson(page.request, `/runs/${approval.run_id}/tools`);
    expect(
      ledger.data.filter((row) => row.tool === "fs_write" && row.status === "completed"),
    ).toHaveLength(1);
    expect(
      ledger.data.filter((row) => row.tool === "fs_read" && row.status === "completed"),
    ).toHaveLength(1);
    const messages = await nativeJson(page.request, `/threads/${threadId}/messages`);
    expect(
      messages.data.some(
        (row) => row.role === "assistant" && JSON.stringify(row.parts).includes(TOOL_VERIFIED),
      ),
    ).toBe(true);
    const digest = createHash("sha256").update(readFileSync(proof)).digest("hex");
    const before = await controllerJson(request, "status");
    const replay = await page.request.post(`${owned.api_url}/api/approvals/${approval.id}/resume`, {
      headers: { origin: owned.frontend_url },
    });
    expect(replay.ok()).toBe(false);
    expect((await controllerJson(request, "status")).model_calls).toBe(before.model_calls);
    expect(createHash("sha256").update(readFileSync(proof)).digest("hex")).toBe(digest);
    await testInfo.attach("measured-tool-proof.json", {
      contentType: "application/json",
      body: JSON.stringify({
        run_id: approval.run_id,
        sha256: digest,
        receipts: ledger.data.map(({ tool, status }) => ({ tool, status })),
      }),
    });
  });

  test("denying and resuming a call reports refusal without creating the requested file", async ({
    page,
  }) => {
    await openWorkspace(page);
    const prompt =
      "[fixture:deny] Request the isolated governed write, then honor the operator decision.";
    const threadId = await startPrompt(page, prompt);
    const approval = await waitingApproval(page, threadId);
    const deniedPath = join(fixture().workspace, "e2e-denied.txt");
    expect(existsSync(deniedPath)).toBe(false);
    const review = await reviewApproval(page, approval);
    await review.getByRole("button", { name: "Deny", exact: true }).click();
    await expect(review.getByRole("button", { name: "Resume run", exact: true })).toBeEnabled();
    const [resumed] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === `/api/approvals/${approval.id}/resume` &&
          response.request().method() === "POST",
      ),
      review.getByRole("button", { name: "Resume run", exact: true }).click(),
    ]);
    expect(resumed.status(), await resumed.text()).toBe(200);
    expect(existsSync(deniedPath)).toBe(false);
    const messages = await nativeJson(page.request, `/threads/${threadId}/messages`);
    expect(
      messages.data.some(
        (row) => row.role === "assistant" && JSON.stringify(row.parts).includes(TOOL_REFUSED),
      ),
    ).toBe(true);
    const ledger = await nativeJson(page.request, `/runs/${approval.run_id}/tools`);
    expect(
      ledger.data.filter((row) => row.tool === "fs_write" && row.status === "completed"),
    ).toHaveLength(0);
    await page.goto(fixture().frontend_url, { waitUntil: "domcontentloaded" });
    await openSavedThread(page, threadId);
    const deniedCard = page
      .getByRole("log", { name: "Conversation transcript" })
      .locator(`[data-file-block][data-tool-id="${approval.call_id}"]`);
    await expect(deniedCard).toBeVisible();
    await expect(deniedCard).not.toContainText("Wrote file");
    await expect(deniedCard).toHaveAttribute("data-tool-status", "error");
  });

  test("approval continuation keeps an explicitly selected non-default model", async ({
    page,
    request,
  }) => {
    await openWorkspace(page);
    const before = await controllerJson(request, "status");
    const threadId = await page.evaluate(async () => {
      const created = await globalThis.__phoenixFetch__("/api/threads", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ metadata: { title: "Selected model continuation" } }),
      });
      if (!created.ok) throw new Error(`Thread creation failed: ${created.status}`);
      const thread = await created.json();
      const response = await globalThis.__phoenixFetch__(
        `/api/threads/${thread.thread_id}/runs/stream`,
        {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            content:
              "[fixture:tool] [fixture:secondary] Use the selected model for the governed proof.",
            model: "fixture-secondary",
          }),
        },
      );
      if (!response.ok) throw new Error(`Run admission failed: ${response.status}`);
      await response.text();
      return thread.thread_id;
    });
    const approval = await waitingApproval(page, threadId);
    expect((await nativeJson(page.request, `/runs/${approval.run_id}`)).model).toBe(
      "fixture-secondary",
    );
    const review = await reviewApproval(page, approval);
    await review.getByRole("button", { name: "Allow once", exact: true }).click();
    await expect(review.getByRole("button", { name: "Resume run", exact: true })).toBeEnabled();
    const [resumed] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === `/api/approvals/${approval.id}/resume` &&
          response.request().method() === "POST",
      ),
      review.getByRole("button", { name: "Resume run", exact: true }).click(),
    ]);
    expect(resumed.status(), await resumed.text()).toBe(200);
    const run = await nativeJson(page.request, `/runs/${approval.run_id}`);
    expect(run).toMatchObject({ model: "fixture-secondary", state: "completed" });
    expect(readFileSync(join(fixture().workspace, "e2e-secondary.txt"), "utf8")).toBe(FILE_PROOF);
    const provider = await controllerJson(request, "status");
    const actualRequests = provider.recent_model_requests.filter(
      (observed) => observed.sequence > before.model_calls,
    );
    expect(actualRequests.map((observed) => observed.model)).toEqual([
      "fixture-secondary-upstream",
      "fixture-secondary-upstream",
      "fixture-secondary-upstream",
    ]);
  });

  test("the composer stop cancels the owning run and aborts the actual held provider stream", async ({
    page,
    request,
  }) => {
    await openWorkspace(page);
    const threadId = await startPrompt(
      page,
      "[fixture:cancel] Keep this isolated provider request open until the operator stops it.",
    );
    await expect(
      page.locator("[data-message-id]").filter({ hasText: WAITING_MARKER }),
    ).toBeVisible();
    const runs = await nativeJson(page.request, `/threads/${threadId}/runs`);
    expect(runs.data).toHaveLength(1);
    expect((await controllerJson(request, "status")).held_requests).toBe(1);
    await page.getByRole("button", { name: "Stop generating", exact: true }).click();
    await expect
      .poll(async () => (await nativeJson(page.request, `/runs/${runs.data[0].id}`)).state)
      .toBe("cancelled");
    await expect.poll(async () => (await controllerJson(request, "status")).held_requests).toBe(0);
  });

  test("a process crash reconciles in-flight work and does not silently repeat the provider request", async ({
    page,
    request,
  }) => {
    await openWorkspace(page);
    const threadId = await startPrompt(
      page,
      "[fixture:crash] Keep the isolated request open for an owned-backend crash test.",
    );
    await expect(
      page.locator("[data-message-id]").filter({ hasText: WAITING_MARKER }),
    ).toBeVisible();
    const runs = await nativeJson(page.request, `/threads/${threadId}/runs`);
    expect(runs.data).toHaveLength(1);
    const before = await controllerJson(request, "status");
    await controllerJson(request, "restart", "POST");
    const recovered = await nativeJson(page.request, `/runs/${runs.data[0].id}`);
    expect(recovered.state).toBe("paused");
    expect((await controllerJson(request, "status")).model_calls).toBe(before.model_calls);
    const events = await nativeJson(page.request, `/runs/${runs.data[0].id}/events`);
    expect(events.data.some((event) => event.kind === "run.recovered")).toBe(true);
    const recovery = events.data.find((event) => event.kind === "run.recovered");
    const detail =
      typeof recovery.payload === "string" ? JSON.parse(recovery.payload) : recovery.payload;
    expect(detail).toMatchObject({ to: "paused", resumable: true });
    expect((await nativeJson(page.request, `/runs/${runs.data[0].id}/tools`)).data).toHaveLength(0);
  });

  test("a retained session loses approval privileges immediately after role revocation", async ({
    page,
    request,
  }) => {
    const owned = fixture();
    await openWorkspace(page);
    const owner = await nativeJson(page.request, "/v1/auth/me");
    const threadId = await startPrompt(
      page,
      "[fixture:tool] Hold this governed request for a permission-revocation check.",
    );
    const approval = await waitingApproval(page, threadId);
    const account = { email: "role-check@phoenix.fixture", password: "Isolated-Role-Check-2026!" };
    const registered = await request.post(`${owned.api_url}/api/v1/auth/register`, {
      data: account,
    });
    expect(registered.status()).toBe(200);
    const secondId = (await registered.json()).id;
    const promoted = await page.request.put(
      `${owned.api_url}/api/v1/auth/users/${secondId}/roles`,
      {
        headers: { origin: owned.frontend_url },
        data: { roles: ["owner"] },
      },
    );
    expect(promoted.status()).toBe(200);
    const login = await request.post(`${owned.api_url}/api/v1/auth/login/local`, {
      headers: { origin: owned.frontend_url },
      data: account,
    });
    expect(login.status()).toBe(200);
    try {
      const revoked = await request.put(`${owned.api_url}/api/v1/auth/users/${owner.id}/roles`, {
        headers: { origin: owned.frontend_url },
        data: { roles: ["viewer"] },
      });
      expect(revoked.status()).toBe(200);
      expect((await nativeJson(page.request, "/v1/auth/me")).roles).toEqual(["viewer"]);
      const forbidden = await page.request.post(
        `${owned.api_url}/api/approvals/${approval.id}/decision`,
        {
          headers: { origin: owned.frontend_url },
          data: { allow: true, scope: "once" },
        },
      );
      expect(forbidden.status()).toBe(403);
      expect((await nativeJson(page.request, `/runs/${approval.run_id}`)).state).toBe(
        "awaiting_approval",
      );
    } finally {
      const restored = await request.put(`${owned.api_url}/api/v1/auth/users/${owner.id}/roles`, {
        headers: { origin: owned.frontend_url },
        data: { roles: ["owner"] },
      });
      expect(restored.status()).toBe(200);
    }
    const denial = await page.request.post(
      `${owned.api_url}/api/approvals/${approval.id}/decision`,
      {
        headers: { origin: owned.frontend_url },
        data: { allow: false, scope: "once" },
      },
    );
    expect(denial.status()).toBe(200);
    const resumed = await page.request.post(
      `${owned.api_url}/api/approvals/${approval.id}/resume`,
      {
        headers: { origin: owned.frontend_url },
      },
    );
    expect(resumed.status()).toBe(200);
  });
});
