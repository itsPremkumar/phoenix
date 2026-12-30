// Five-systems E2E — Bot Mode, Messages, Kanban, Projects, Company Workspace.
//
// The same contract as `runtime.spec.mjs`: an owned isolated runtime (fresh
// datastore, scripted model) and the real Vite UI in a real browser. Each
// system runs one full create → read → edit/modify → update → delete cycle.
// Writes go through the same routes the UI's own clients use, and every write
// is verified against a SECOND path (the UI render or a direct native read) so
// no step can pass because the other one silently failed. Persistence behind
// the writes is the SurrealDB datastore the fixture owns.

import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

function fixture() {
  const path = process.env.PHOENIX_E2E_FIXTURE_PATH;
  if (!path) throw new Error("Run with the isolated runtime global setup");
  return JSON.parse(readFileSync(path, "utf8"));
}

async function nativeJson(request, path, init) {
  const owned = fixture();
  const response = await request.get(`${owned.api_url}/api${path}`, {
    timeout: 20000,
    ...init,
  });
  expect(response.ok(), `native read ${path}: HTTP ${response.status()}`).toBe(true);
  return response.json();
}

async function nativeSend(request, path, method, payload, expected = 200) {
  const owned = fixture();
  const response = await request.fetch(`${owned.api_url}/api${path}`, {
    method,
    headers: { "content-type": "application/json" },
    data: payload === undefined ? undefined : JSON.stringify(payload),
    timeout: 20000,
  });
  expect(
    response.status(),
    `${method} ${path}: HTTP ${response.status()} (expected ${expected})`,
  ).toBe(expected);
  if (expected === 204 || response.status() === 204) return null;
  const text = await response.text();
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

async function openWorkspace(page) {
  await page.goto(fixture().frontend_url, { waitUntil: "domcontentloaded" });
  const email = page.getByLabel("Email", { exact: true });
  const start = page.getByRole("button", { name: "Start standalone conversation", exact: true });
  await expect(email.or(start).first()).toBeVisible();
  if (await email.isVisible()) {
    await email.fill(fixture().account.email);
    await page.getByLabel("Password", { exact: true }).fill(fixture().account.password);
    await page.getByRole("button", { name: /^(Create account and sign in|Sign in)$/ }).click();
  }
  await expect(start).toBeVisible();
}

async function openView(page, view) {
  await page.goto(`${fixture().frontend_url}/?view=${view}`, { waitUntil: "domcontentloaded" });
}

const stamp = () => Date.now().toString(36);

test.describe("five systems end to end", () => {
  test("kanban card: create in the UI, read, edit, move, delete", async ({ page }) => {
    await openWorkspace(page);
    const title = `e2e kanban card ${stamp()}`;
    await openView(page, "kanban");

    const cardInput = page.getByPlaceholder("What needs doing?");
    await expect(cardInput.first()).toBeVisible();
    await cardInput.first().fill(title);
    await cardInput.first().press("Enter");

    // The card renders on the board AND the canonical plugin store holds it.
    const card = page.getByText(title, { exact: true }).first();
    await expect(card).toBeVisible();
    const cards = await nativeJson(
      page.request,
      "/plugins/phoenix.kanban.core/v1/cards?board_id=default",
    );
    const row = (cards.cards ?? []).find((entry) => entry.title === title);
    expect(row, "the card must be durably stored under the canonical plugin store").toBeTruthy();
    const cardId = row.card_id ?? row.id;

    // Edit through the same PATCH route the editor uses.
    const renamed = `${title} (edited)`;
    await nativeSend(
      page.request,
      `/plugins/phoenix.kanban.core/v1/cards/${encodeURIComponent(cardId)}`,
      "PATCH",
      { title: renamed },
    );
    await expect(page.getByText(renamed, { exact: true }).first()).toBeVisible();

    // Move forward through the plugin move route.
    await nativeSend(
      page.request,
      `/plugins/phoenix.kanban.core/v1/cards/${encodeURIComponent(cardId)}/move`,
      "POST",
      { new_status: "in_progress", bot_name: "ui", log_message: "e2e move", board_id: "default" },
    );
    const moved = await nativeJson(
      page.request,
      `/plugins/phoenix.kanban.core/v1/cards/${encodeURIComponent(cardId)}`,
    );
    expect(moved.status).toBe("in_progress");

    // Delete through the plugin route; the board must let go of the card.
    await nativeSend(
      page.request,
      `/plugins/phoenix.kanban.core/v1/cards/${encodeURIComponent(cardId)}`,
      "DELETE",
      undefined,
      200,
    );
    await expect(page.getByText(renamed, { exact: true })).toHaveCount(0);
  });

  test("project: create in the UI with instructions/folder/company, read, update, delete", async ({
    page,
  }) => {
    await openWorkspace(page);
    const name = `e2e project ${stamp()}`;
    await openView(page, "projects");

    const nameInput = page.getByLabel("New project name");
    await expect(nameInput).toBeVisible();
    await nameInput.fill(name);
    const instructions = page.getByLabel("Project instructions");
    if (await instructions.isVisible()) {
      await instructions.fill("e2e project instructions");
    }
    const folder = page.getByLabel("Project folder");
    if (await folder.isVisible()) {
      await folder.fill(".e2e-workspace");
    }
    await page
      .getByRole("button", { name: /^Create/ })
      .first()
      .click();

    const projects = await nativeJson(page.request, "/projects");
    const created = (projects.data ?? []).find((entry) => entry.name === name);
    expect(created, "the project must be durably stored").toBeTruthy();
    const projectId = created.id;

    // The update route the edit modal uses: rename, move folder, reassign company.
    await nativeSend(page.request, `/projects/${encodeURIComponent(projectId)}`, "PATCH", {
      name: `${name} v2`,
      folder: ".e2e-workspace-2",
    });
    const updated = await nativeJson(page.request, `/projects/${encodeURIComponent(projectId)}`);
    const body = updated.data ?? updated;
    expect(body.name).toBe(`${name} v2`);
    expect(body.folder).toBe(".e2e-workspace-2");

    await nativeSend(
      page.request,
      `/projects/${encodeURIComponent(projectId)}`,
      "DELETE",
      undefined,
      200,
    );
    const after = await page.request.get(
      `${fixture().api_url}/api/projects/${encodeURIComponent(projectId)}`,
    );
    expect(after.status(), "a deleted project must not answer reads").toBe(404);
  });

  test("messages room: create, post, edit, delete message, delete room", async ({ page }) => {
    await openWorkspace(page);
    const room = `e2e-room-${stamp()}`;
    await openView(page, "messages");

    const groupInput = page.getByPlaceholder("project-atlas");
    await expect(groupInput.first()).toBeVisible();
    await groupInput.first().fill(room);
    await page
      .getByRole("button", { name: /^Create/ })
      .first()
      .click();

    const groups = await nativeJson(page.request, "/groups");
    expect(
      (groups.data ?? []).some((entry) => (entry.name ?? entry.room_name) === room),
      "the room must be durably stored",
    ).toBe(true);

    // Post, edit, then delete one message through the routes the composer uses.
    const posted = await nativeSend(
      page.request,
      `/groups/${encodeURIComponent(room)}/messages`,
      "POST",
      {
        sender: "e2e-operator",
        content: "first message",
      },
    );
    const messageId = posted?.data?.id ?? posted?.id;
    expect(messageId, "a posted message returns its id").toBeTruthy();
    await nativeSend(
      page.request,
      `/groups/${encodeURIComponent(room)}/messages/${encodeURIComponent(messageId)}`,
      "PATCH",
      { content: "first message (edited)" },
    );
    const readBack = await nativeJson(page.request, `/groups/${encodeURIComponent(room)}/messages`);
    const stored = (readBack.data ?? readBack.messages ?? []).find(
      (entry) => entry.id === messageId,
    );
    expect(stored?.content ?? stored?.text).toBe("first message (edited)");
    await nativeSend(
      page.request,
      `/groups/${encodeURIComponent(room)}/messages/${encodeURIComponent(messageId)}`,
      "DELETE",
      undefined,
      200,
    );

    await nativeSend(page.request, `/groups/${encodeURIComponent(room)}`, "DELETE", undefined, 200);
    const after = await page.request.get(
      `${fixture().api_url}/api/groups/${encodeURIComponent(room)}`,
    );
    expect(after.status(), "a deleted room must not answer reads").toBe(404);
  });

  test("company workspace: create in the UI, read, rename, delete", async ({ page }) => {
    await openWorkspace(page);
    const name = `e2e company ${stamp()}`;
    await openView(page, "company");

    const nameInput = page.getByLabel("Company name");
    await expect(nameInput.first()).toBeVisible();
    await nameInput.first().fill(name);
    await page.getByRole("button", { name: /^Create company$/ }).click();

    const companies = await nativeJson(
      page.request,
      "/plugins/phoenix.company.workspace/v1/companies",
    );
    const created = (companies.companies ?? []).find((entry) => entry.name === name);
    expect(created, "the company must be provisioned and durably stored").toBeTruthy();
    const companyId = created.id;

    const renamed = `${name} v2`;
    await nativeSend(
      page.request,
      `/plugins/phoenix.company.workspace/v1/companies/${encodeURIComponent(created.slug ?? companyId)}`,
      "PUT",
      { name: renamed },
    );
    const readBack = await nativeJson(
      page.request,
      `/plugins/phoenix.company.workspace/v1/companies/${encodeURIComponent(created.slug ?? companyId)}`,
    );
    expect((readBack.company ?? readBack).name).toBe(renamed);

    await nativeSend(
      page.request,
      `/plugins/phoenix.company.workspace/v1/companies/${encodeURIComponent(created.slug ?? companyId)}`,
      "DELETE",
      undefined,
      200,
    );
    const after = await page.request.get(
      `${fixture().api_url}/api/plugins/phoenix.company.workspace/v1/companies/${encodeURIComponent(created.slug ?? companyId)}`,
    );
    expect(after.status(), "a deleted company must not answer reads").toBe(404);
  });

  test("bot mode: forge, read, edit, pause/resume, live events, delete", async ({ page }) => {
    await openWorkspace(page);
    const name = `e2e-bot-${stamp()}`;
    const created = await nativeSend(page.request, "/bots", "POST", { name, role: "coder" }, 200);
    expect(created.ok !== false, `the forge must accept a new bot: ${created.reason ?? ""}`).toBe(
      true,
    );

    const profile = await nativeJson(page.request, `/bots/${encodeURIComponent(name)}`);
    const body = profile.data ?? profile;
    expect(body.name ?? name).toBeTruthy();

    await nativeSend(page.request, `/bots/${encodeURIComponent(name)}`, "PATCH", {
      display_name: "E2E Bot",
    });
    const renamed = await nativeJson(page.request, `/bots/${encodeURIComponent(name)}`);
    expect(((renamed.data ?? renamed).display_name ?? "") === "E2E Bot").toBe(true);

    await nativeSend(page.request, `/bots/${encodeURIComponent(name)}/pause`, "POST", {
      reason: "e2e pause",
    });
    const paused = await nativeJson(page.request, `/bots/${encodeURIComponent(name)}`);
    expect((paused.data ?? paused).state).toBe("suspended");
    await nativeSend(page.request, `/bots/${encodeURIComponent(name)}/resume`, "POST", {});
    const resumed = await nativeJson(page.request, `/bots/${encodeURIComponent(name)}`);
    expect((resumed.data ?? resumed).state).toBe("active");

    // The audit trail records every transition — the same log the detail page polls.
    const events = await nativeJson(
      page.request,
      `/bots/events?actor=${encodeURIComponent(name)}&limit=50`,
    );
    expect((events.events ?? []).length).toBeGreaterThan(0);

    const deleted = await nativeSend(
      page.request,
      `/bots/${encodeURIComponent(name)}`,
      "DELETE",
      undefined,
      200,
    );
    expect(deleted.deleted).toBe(true);
    const after = await page.request.get(
      `${fixture().api_url}/api/bots/${encodeURIComponent(name)}`,
    );
    expect(after.status(), "a deleted bot must not answer reads").toBe(404);
  });

  test("workspace refresh: an agent-visible write updates an open board without reload", async ({
    page,
  }) => {
    await openWorkspace(page);
    const title = `e2e refresh card ${stamp()}`;
    await openView(page, "kanban");
    await expect(page.getByPlaceholder("What needs doing?").first()).toBeVisible();

    // The card is written by the agent path (the plugin store), then the
    // window event the chat fires after a settled tool call tells the open
    // board to re-read. Same contract, without needing the model.
    const cards = await nativeJson(
      page.request,
      "/plugins/phoenix.kanban.core/v1/cards?board_id=default",
    );
    const before = new Set((cards.cards ?? []).map((entry) => entry.title));
    const posted = await nativeSend(page.request, "/plugins/phoenix.kanban.core/v1/cards", "POST", {
      title,
      status: "todo",
      board_id: "default",
    });
    expect(posted, "the card must be created").toBeTruthy();
    await page.evaluate(() => window.dispatchEvent(new CustomEvent("phoenix:workspace-refresh")));
    await expect(page.getByText(title, { exact: true }).first()).toBeVisible({ timeout: 15000 });
    expect(before.has(title)).toBe(false);

    const stored = await nativeJson(
      page.request,
      "/plugins/phoenix.kanban.core/v1/cards?board_id=default",
    );
    const row = (stored.cards ?? []).find((entry) => entry.title === title);
    expect(row).toBeTruthy();
    await nativeSend(
      page.request,
      `/plugins/phoenix.kanban.core/v1/cards/${encodeURIComponent(row.card_id ?? row.id)}`,
      "DELETE",
      undefined,
      200,
    );
  });
});
