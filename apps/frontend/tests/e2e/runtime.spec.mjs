import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";

function fixture() {
  const path = process.env.PHOENIX_E2E_FIXTURE_PATH;
  if (!path) throw new Error("Run with the isolated runtime global setup");
  const value = JSON.parse(readFileSync(path, "utf8"));
  if (value.schema_version !== 1 || value.operator_datastore_used !== false
      || !value.binary.endsWith(process.platform === "win32" ? "phoenix-verification.exe" : "phoenix-verification")
      || !value.frontend_artifact?.dist.startsWith(".next/verify-")) throw new Error("Not an owned verification fixture");
  return value;
}

async function nativeJson(request, path) {
  const owned = fixture();
  const response = await request.get(`${owned.api_url}/api${path}`, {
    headers: { authorization: `Bearer ${owned.api_token}` }, timeout: 20000,
  });
  expect(response.ok(), `isolated native read ${path}: HTTP ${response.status()}`).toBe(true);
  return response.json();
}

async function submit(page, prompt) {
  await page.getByRole("button", { name: "Start standalone conversation", exact: true }).click();
  await page.getByRole("textbox", { name: "Message the agent", exact: true }).fill(prompt);
  const [response] = await Promise.all([
    page.waitForResponse((response) => response.request().method() === "POST"
      && /\/api\/threads\/thr_[^/]+\/runs\/stream$/.test(new URL(response.url()).pathname)),
    page.getByRole("button", { name: "Send message", exact: true }).click(),
  ]);
  expect(response.status()).toBe(200);
  const threadId = /\/threads\/(thr_[^/]+)\//.exec(new URL(response.url()).pathname)[1];
  // The expected marker does not occur in the submitted prompt. A user bubble
  // must not count as a successful provider answer.
  await expect(page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send message", exact: true })).toBeVisible();
  return threadId;
}

test.describe("isolated scripted-provider runtime", () => {
  test("default chat reaches the model, authoritative usage, and fresh-browser persisted history", async ({ page, browser, request }) => {
    const owned = fixture();
    const drafts = [];
    page.on("request", (request) => {
      if (/\/api\/threads\/(?:local-|new-)/.test(request.url())) drafts.push(new URL(request.url()).pathname);
    });
    await page.goto(owned.frontend_url, { waitUntil: "domcontentloaded" });
    const prompt = "Isolated browser chat: respond briefly with your configured model and do not use tools.";
    const threadId = await submit(page, prompt);
    const messages = await nativeJson(request, `/threads/${threadId}/messages`);
    const runs = await nativeJson(request, `/threads/${threadId}/runs`);
    const usage = await nativeJson(request, `/threads/${threadId}/token-usage`);
    expect(messages.data.some((message) => message.role === "assistant"
      && message.parts.some((part) => part.text === "PHOENIX_ISOLATED_OK"))).toBe(true);
    expect(runs.data).toHaveLength(1);
    expect(runs.data[0]).toMatchObject({ model: "fixture-model", state: "completed", tokens_in: 20, tokens_out: 8 });
    expect(usage).toMatchObject({ runs: 1, tokens_in: 20, tokens_out: 8, steps: 1 });
    const relayedUsage = await page.evaluate(async (id) => {
      const response = await fetch(`/api/threads/${id}/token-usage`);
      return { status: response.status, body: await response.json() };
    }, threadId);
    expect(relayedUsage).toMatchObject({ status: 200, body: { total_input_tokens: 20, total_output_tokens: 8, total_tokens: 28 } });
    expect(drafts).toEqual([]);

    await page.reload({ waitUntil: "domcontentloaded" });
    const conversation = page.getByRole("region", { name: "Standalone conversations" })
      .getByRole("button", { name: prompt.slice(0, 30), exact: true });
    await conversation.click();
    await expect(page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" })).toBeVisible();

    const freshContext = await browser.newContext();
    try {
      const freshPage = await freshContext.newPage();
      await freshPage.goto(owned.frontend_url, { waitUntil: "domcontentloaded" });
      await freshPage.getByRole("region", { name: "Standalone conversations" })
        .getByRole("button", { name: prompt.slice(0, 30), exact: true }).click();
      await expect(freshPage.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" })).toBeVisible();
    } finally {
      await freshContext.close();
    }
  });

  test("voice obtains a one-use ticket for this backend and reports unavailable speech engines honestly", async ({ page, request }) => {
    const owned = fixture();
    let issued;
    let capabilities;
    const sockets = [];
    page.on("response", async (response) => {
      if (new URL(response.url()).pathname === "/api/multimodal/voice/session" && response.ok()) issued = await response.json();
    });
    page.on("websocket", (socket) => {
      sockets.push(socket.url());
      socket.on("framereceived", (frame) => {
        if (typeof frame.payload !== "string") return;
        try {
          const value = JSON.parse(frame.payload);
          if (value.type === "capabilities") capabilities = value.data;
        } catch { /* Non-JSON frames are not capability evidence. */ }
      });
    });
    await page.goto(owned.frontend_url, { waitUntil: "domcontentloaded" });
    await expect.poll(() => Boolean(issued && capabilities)).toBe(true);
    expect(new URL(issued.websocket_url).origin).toBe(owned.api_url.replace(/^http/, "ws"));
    expect(sockets.every((url) => new URL(url).origin === owned.api_url.replace(/^http/, "ws"))).toBe(true);
    expect(issued.websocket_url).not.toContain(owned.api_token);
    expect(capabilities.rows.some((row) => row.capability === "stt" && row.status === "available")).toBe(false);
    await expect(page.getByTestId("voice-realtime-toggle")).toBeDisabled();
    await expect(page.getByTestId("voice-realtime-toggle")).toHaveAttribute("title", /real-time voice unavailable/);

    const unauthorized = await request.post(`${owned.api_url}/api/multimodal/voice/session`, { data: { origin: owned.frontend_url } });
    expect(unauthorized.status()).toBe(401);
    const replay = await page.evaluate((url) => new Promise((done) => {
      const socket = new WebSocket(url);
      const timeout = setTimeout(() => { socket.close(); done("timeout"); }, 10000);
      socket.onopen = () => { clearTimeout(timeout); socket.close(); done("opened"); };
      socket.onerror = () => { clearTimeout(timeout); done("rejected"); };
    }), issued.websocket_url);
    expect(replay).toBe("rejected");
  });

  test("owned-backend restart preserves canonical messages, runs, and accounting", async ({ page, request }) => {
    const owned = fixture();
    await page.goto(owned.frontend_url, { waitUntil: "domcontentloaded" });
    const prompt = "Isolated restart chat: answer briefly using your configured model, without tools.";
    const threadId = await submit(page, prompt);
    const before = {
      messages: await nativeJson(request, `/threads/${threadId}/messages`),
      runs: await nativeJson(request, `/threads/${threadId}/runs`),
      usage: await nativeJson(request, `/threads/${threadId}/token-usage`),
    };
    const restarted = await request.post(`${owned.control_url}/restart`, {
      headers: { authorization: `Bearer ${owned.control_token}` }, timeout: 90000,
    });
    expect(restarted.status()).toBe(200);
    expect((await restarted.json()).restarted).toBe(true);
    expect(fixture().backend_pid).not.toBe(owned.backend_pid);
    expect(await nativeJson(request, `/threads/${threadId}/messages`)).toEqual(before.messages);
    expect(await nativeJson(request, `/threads/${threadId}/runs`)).toEqual(before.runs);
    expect(await nativeJson(request, `/threads/${threadId}/token-usage`)).toEqual(before.usage);
    await page.reload({ waitUntil: "domcontentloaded" });
    await page.getByRole("region", { name: "Standalone conversations" })
      .getByRole("button", { name: prompt.slice(0, 30), exact: true }).click();
    await expect(page.locator("[data-message-id]").filter({ hasText: "PHOENIX_ISOLATED_OK" })).toBeVisible();
  });
});
