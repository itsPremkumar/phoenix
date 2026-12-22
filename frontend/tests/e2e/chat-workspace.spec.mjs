import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const SCREENSHOTS = join(import.meta.dirname, "..", "..", "test-results", "chat-workspace");

async function openChat(page, bots = []) {
  let projectConversationCreated = false;
  const projectThreadReads = [];
  const threadCreationBodies = [];
  const threadMoves = [];
  const membershipReadCounts = new Map();
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname;
    const json = (body, status = 200) =>
      route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
      });

    if (path === "/api/v1/auth/me") {
      return json({
        authenticated: true,
        id: "ui-review-session",
        kind: "session",
        email: "review@example.test",
        display_name: "UI Review",
        roles: ["owner"],
      });
    }
    if (path === "/api/features") {
      return json({
        agents_api: { enabled: true },
        browser_control: { enabled: true },
        web_search: { enabled: true },
        web_read: { enabled: true },
        mcp_tasks: { enabled: false },
        subagent_batches: { worker_running: false },
      });
    }
    if (path === "/api/ops/version") return json({ version: "0.1.0" });
    if (path === "/api/suggestions/config") return json({ enabled: true });
    if (path === "/api/bots") return json(bots);
    if (/^\/api\/bots\/[^/]+\/projects$/.test(path)) {
      const botName = decodeURIComponent(path.split("/")[3] ?? "");
      const projectsByBot = {
        "ui-review-agent-1": [
          { id: "project_security_audit", name: "Security audit 2026", role: "reviewer" },
        ],
        "ui-review-agent-2": [
          { id: "project_customer_portal", name: "Customer portal", role: "researcher" },
        ],
      };
      if (botName === "ui-review-agent-3") {
        const reads = membershipReadCounts.get(botName) ?? 0;
        membershipReadCounts.set(botName, reads + 1);
        if (reads === 0) return json({ error: "Synthetic membership read failure." }, 503);
      }
      return json({ projects: projectsByBot[botName] ?? [] });
    }
    if (path === "/api/projects") {
      return json([
        {
          id: "project_customer_portal",
          name: "Customer portal",
          instructions: "Synthetic project for the frontend visual review.",
          status: "active",
          folder: "C:\\phoenix-ui-review\\customer-portal",
          created_at: "2026-12-21T00:00:00Z",
          updated_at: "2026-12-21T00:00:00Z",
        },
        {
          id: "project_security_audit",
          name: "Security audit 2026",
          instructions: "Synthetic project used to verify agent scoped project selection.",
          status: "active",
          folder: "C:\\phoenix-ui-review\\security-audit",
          created_at: "2026-12-21T00:00:00Z",
          updated_at: "2026-12-21T00:00:00Z",
        },
      ]);
    }
    if (path === "/api/threads/search") return json([]);
    if (/^\/api\/projects\/[^/]+\/threads$/.test(path)) {
      projectThreadReads.push(projectConversationCreated);
      return json(
        projectConversationCreated
          ? [
              {
                thread_id: "thr_ui_review",
                display_name: "Chat page UI review",
                created_at: "2026-12-21T00:00:00Z",
                updated_at: "2026-12-21T00:00:00Z",
                message_count: 2,
              },
            ]
          : [],
      );
    }
    if (path === "/api/threads" && request.method() === "POST") {
      const body = request.postDataJSON();
      threadCreationBodies.push(body);
      projectConversationCreated = body.workspace === "C:\\phoenix-ui-review\\customer-portal";
      return json({ thread_id: "thr_ui_review" });
    }
    if (/^\/api\/threads\/[^/]+\/move$/.test(path) && request.method() === "POST") {
      threadMoves.push(request.postDataJSON());
      return json({ moved: true });
    }
    if (/^\/api\/threads\/[^/]+\/messages\/page$/.test(path)) return json([]);
    if (/^\/api\/threads\/[^/]+\/goal$/.test(path)) return json({ goal: null });
    if (/^\/api\/threads\/[^/]+\/network-waits$/.test(path)) {
      return json({ reported: true, waits: [], bounded: false, total_waits: 0, returned_waits: 0 });
    }
    if (/^\/api\/threads\/[^/]+\/runs\/stream$/.test(path) && request.method() === "POST") {
      return route.fulfill({
        status: 200,
        contentType: "text/event-stream",
        body: [
          'data: {"type":"started","run_id":"run_ui_review"}\n\n',
          'data: {"type":"text_delta","text":"The chat workspace is ready. Your message and response are both visible in the conversation."}\n\n',
          'data: {"type":"completed","message_id":"assistant-ui-review"}\n\n',
        ].join(""),
      });
    }
    if (request.method() === "OPTIONS") return route.fulfill({ status: 204 });
    return json([]);
  });

  await page.goto("/?view=chat", { waitUntil: "domcontentloaded" });

  const start = page.getByRole("button", { name: "Start standalone conversation", exact: true });
  await expect(start).toBeVisible({ timeout: 30000 });
  await expect(page.locator("main").first()).toBeVisible();
  await expect(page.getByText("Gateway online", { exact: true })).toBeVisible({ timeout: 30000 });
  await expect(page.getByText(/0 local chats • 0 local msgs/)).toBeVisible();
  return { projectThreadReads, threadCreationBodies, threadMoves };
}

async function capture(page, testInfo, name) {
  mkdirSync(SCREENSHOTS, { recursive: true });
  const path = join(SCREENSHOTS, `${name}.png`);
  await page.screenshot({ path, fullPage: true, animations: "disabled" });
  await testInfo.attach(`${name}.png`, { path, contentType: "image/png" });
  return path;
}

async function expectNoHorizontalOverflow(page, width) {
  const dimensions = await page.evaluate(() => ({
    viewport: window.innerWidth,
    document: document.documentElement.scrollWidth,
  }));
  expect(dimensions.viewport).toBe(width);
  expect(dimensions.document, `page width at ${width}px`).toBeLessThanOrEqual(width);
}

test("chat workspace design, project controls, inspector and responsive transcript", async ({
  page,
}, testInfo) => {
  const pageErrors = [];
  const consoleErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") {
      consoleErrors.push(message.text());
    }
  });

  const { projectThreadReads, threadCreationBodies } = await openChat(page);
  await expect(page.getByRole("heading", { level: 2 })).toBeVisible();
  await expect(page.getByRole("group", { name: "Suggested starters" })).toBeVisible();
  const starterGrid = page.getByRole("group", { name: "Suggested starters" });
  const starterLayout = await starterGrid.evaluate((grid) => {
    const cards = Array.from(grid.querySelectorAll("[data-starter]"));
    const [first, second, third] = cards.map((card) => card.getBoundingClientRect());
    const bounds = grid.getBoundingClientRect();
    return {
      firstTop: first?.top ?? 0,
      secondTop: second?.top ?? 0,
      thirdTop: third?.top ?? 0,
      gridCenter: bounds.left + bounds.width / 2,
      thirdCenter: third ? third.left + third.width / 2 : 0,
    };
  });
  expect(Math.abs(starterLayout.firstTop - starterLayout.secondTop)).toBeLessThan(1);
  expect(starterLayout.thirdTop).toBeGreaterThan(starterLayout.secondTop);
  expect(Math.abs(starterLayout.thirdCenter - starterLayout.gridCenter)).toBeLessThan(12);
  await expect(page.getByText("Customer portal", { exact: true }).first()).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Composer project: No project" }),
  ).toBeVisible();
  await expect(
    page
      .locator('[data-shell="project-context"]')
      .getByRole("button", { name: /Conversation project:/ }),
  ).toHaveCount(0);
  await expect(page.getByRole("tablist", { name: "Chat inspector" })).toBeVisible();
  await expectNoHorizontalOverflow(page, 1440);
  await capture(page, testInfo, "chat-workspace-empty-1440");

  const projectPicker = page.getByRole("button", { name: "Composer project: No project" });
  await projectPicker.click();
  const projectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: No project",
  });
  await expect(projectMenu).toBeVisible();
  await projectMenu.getByRole("button", { name: /Customer portal/ }).click();
  const customerProjectTrigger = page.getByRole("button", {
    name: "Composer project: Customer portal",
  });
  await expect(customerProjectTrigger).toBeVisible();
  await customerProjectTrigger.click();
  const selectedProjectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: Customer portal",
  });
  await expect(selectedProjectMenu).toBeVisible();
  await expect(
    selectedProjectMenu.getByRole("button", { name: /New conversation in Customer portal/ }),
  ).toBeVisible();
  await selectedProjectMenu
    .getByRole("button", { name: /New conversation in Customer portal/ })
    .click();
  const starter = page.getByRole("button", { name: /Explain this codebase/ });
  await starter.click();
  const composer = page.getByRole("textbox", { name: "Message the agent", exact: true });
  await expect(composer).toHaveValue(/Explain the codebase structure/);

  const prompt = "For this UI review, show the user question and assistant response in the chat.";
  await composer.fill(prompt);
  const projectReadsBeforeSend = projectThreadReads.length;
  const streamResponsePromise = page.waitForResponse(
    (response) =>
      response.request().method() === "POST" &&
      /\/api\/threads\/thr_[^/]+\/runs\/stream$/.test(new URL(response.url()).pathname),
  );
  await page.getByRole("button", { name: "Send message", exact: true }).click();
  const streamResponse = await streamResponsePromise;
  expect(streamResponse.status()).toBe(200);
  await expect(
    page.locator("[data-message-id]").filter({ hasText: "The chat workspace is ready." }),
  ).toBeVisible({ timeout: 5000 });
  expect(threadCreationBodies.at(-1)?.workspace).toBe("C:\\phoenix-ui-review\\customer-portal");
  await expect.poll(() => projectThreadReads.length).toBeGreaterThan(projectReadsBeforeSend);
  expect(projectThreadReads.at(-1)).toBe(true);
  await expect(page.getByText("Chat page UI review", { exact: true })).toBeVisible();
  await expect(
    page.getByText("No conversations in this project yet.", { exact: true }),
  ).toHaveCount(0);
  await expect(
    page.getByText("This new conversation will open in the selected project.", { exact: true }),
  ).toHaveCount(0);
  const assistantMessage = page
    .locator("[data-message-id]")
    .filter({ hasText: "The chat workspace is ready." });
  await expect(assistantMessage).toBeInViewport({ ratio: 0.2 });
  await expect(page.locator("[data-message-id]").filter({ hasText: prompt })).toBeVisible();
  const conversationActions = page.getByRole("toolbar", { name: "Conversation actions" });
  await page.setViewportSize({ width: 1920, height: 1080 });
  await expectNoHorizontalOverflow(page, 1920);
  const wideMoreActions = conversationActions.locator("details");
  await expect(wideMoreActions).toBeVisible();
  await wideMoreActions.locator("summary").click();
  await expect(wideMoreActions.getByRole("button", { name: "Copy chat" })).toBeVisible();
  await expect(wideMoreActions.getByRole("button", { name: "Export" })).toBeVisible();
  await expect(wideMoreActions.getByRole("button", { name: /Workspace/ })).toBeVisible();
  await wideMoreActions.locator("summary").click();
  await page.setViewportSize({ width: 1440, height: 1000 });
  const inspectorToggle = page.getByRole("button", { name: "Toggle the chat inspector" });
  if ((await inspectorToggle.getAttribute("aria-expanded")) !== "true") {
    await inspectorToggle.click();
  }
  await expect(page.getByRole("tablist", { name: "Chat inspector" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "Conversation", exact: true })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await capture(page, testInfo, "chat-workspace-conversation-1440");

  const inspectorTabs = page.getByRole("tablist", { name: "Chat inspector" });
  await inspectorTabs.getByRole("tab", { name: "Files", exact: true }).click();
  await expect(page.locator('[data-inspector-panel="files"]')).toBeVisible();
  await inspectorTabs.getByRole("tab", { name: "Conversation", exact: true }).click();
  await expect(page.locator('[data-inspector-panel="conversation"]')).toBeVisible();

  await page.getByRole("button", { name: "Toggle the chat inspector" }).click();
  await expect(page.getByRole("tablist", { name: "Chat inspector" })).toHaveCount(0);

  await page.setViewportSize({ width: 1280, height: 900 });
  await expectNoHorizontalOverflow(page, 1280);
  await expect(composer).toBeVisible();
  await page.getByRole("button", { name: "Toggle the chat inspector" }).click();
  await expect(page.locator("[data-chat-inspector]")).toBeVisible();
  await page.getByRole("button", { name: "Toggle the chat inspector" }).click();
  await expect(page.locator("[data-chat-inspector]")).toHaveCount(0);

  await page.setViewportSize({ width: 1024, height: 900 });
  await expectNoHorizontalOverflow(page, 1024);
  await expect(composer).toBeVisible();
  await page.getByRole("button", { name: "Toggle the chat inspector" }).click();
  await expect(page.getByRole("dialog", { name: "Chat inspector" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Chat inspector" })).toHaveCount(0);

  await page.setViewportSize({ width: 768, height: 1024 });
  await expectNoHorizontalOverflow(page, 768);
  await expect(composer).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start new conversation", exact: true }),
  ).toBeInViewport({ ratio: 0.9 });
  await expect(page.getByRole("button", { name: "Toggle the chat inspector" })).toBeInViewport({
    ratio: 0.9,
  });
  await expect(assistantMessage).toBeInViewport({ ratio: 0.2 });
  await capture(page, testInfo, "chat-workspace-conversation-768");

  await page.setViewportSize({ width: 375, height: 812 });
  await expectNoHorizontalOverflow(page, 375);
  await expect(composer).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start new conversation", exact: true }),
  ).toBeInViewport({ ratio: 0.9 });
  await expect(page.getByRole("button", { name: "Toggle the chat inspector" })).toBeInViewport({
    ratio: 0.9,
  });
  const actionToolbar = page.getByRole("toolbar", { name: "Conversation actions" });
  const actionDimensions = await actionToolbar.evaluate((element) => ({
    clientWidth: element.clientWidth,
    scrollWidth: element.scrollWidth,
    height: element.getBoundingClientRect().height,
  }));
  expect(actionDimensions.scrollWidth).toBeLessThanOrEqual(actionDimensions.clientWidth);
  expect(actionDimensions.height).toBeLessThanOrEqual(32);
  const moreActions = actionToolbar.locator("details");
  await moreActions.locator("summary").click();
  await expect(moreActions.getByRole("button", { name: "Copy chat" })).toBeVisible();
  await expect(moreActions.getByRole("button", { name: "Export" })).toBeVisible();
  await expect(moreActions.getByRole("button", { name: /Workspace/ })).toBeVisible();
  await moreActions.locator("summary").click();
  await expect(assistantMessage).toBeInViewport({ ratio: 0.2 });
  await capture(page, testInfo, "chat-workspace-conversation-375");

  await page.setViewportSize({ width: 320, height: 740 });
  await expectNoHorizontalOverflow(page, 320);
  await expect(composer).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start new conversation", exact: true }),
  ).toBeInViewport({ ratio: 0.9 });
  await expect(page.getByRole("button", { name: "Toggle the chat inspector" })).toBeInViewport({
    ratio: 0.9,
  });
  const compactActions = await actionToolbar.evaluate((element) => ({
    width: element.clientWidth,
    scrollWidth: element.scrollWidth,
    height: element.getBoundingClientRect().height,
  }));
  expect(compactActions.scrollWidth).toBeLessThanOrEqual(compactActions.width);
  expect(compactActions.height).toBeLessThanOrEqual(32);
  await page.setViewportSize({ width: 375, height: 812 });

  await page.getByRole("button", { name: "Toggle the chat inspector" }).click();
  await expect(page.getByRole("dialog", { name: "Chat inspector" })).toBeVisible();
  await expect(page.getByRole("tablist", { name: "Chat inspector" })).toBeVisible();
  await capture(page, testInfo, "chat-inspector-mobile-375");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Chat inspector" })).toHaveCount(0);

  expect(pageErrors, "uncaught page errors").toEqual([]);
  expect(consoleErrors, "browser console errors").toEqual([]);
});

test("agent and project pickers stay opaque and within a short viewport", async ({
  page,
}, testInfo) => {
  const bots = Array.from({ length: 14 }, (_, index) => ({
    name: `ui-review-agent-${index + 1}`,
    display_name: `UI Review Agent ${index + 1}`,
    role: index % 2 === 0 ? "researcher" : "reviewer",
    status: "active",
  }));
  const { threadCreationBodies, threadMoves } = await openChat(page, bots);
  await page.setViewportSize({ width: 867, height: 650 });
  await expectNoHorizontalOverflow(page, 867);
  const inspectorToggle = page.getByRole("button", { name: "Toggle the chat inspector" });
  if ((await inspectorToggle.getAttribute("aria-expanded")) === "true") {
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Chat inspector" })).toHaveCount(0);
  }

  const agentTrigger = page.getByRole("button", { name: "Choose agent: Phoenix" });
  await agentTrigger.click();
  const agentMenu = page.getByRole("dialog", { name: "Options for Phoenix" });
  await expect(agentMenu).toBeVisible();
  await expect(agentMenu.getByRole("button", { name: "Bot settings" })).toBeVisible();
  const agentBounds = await agentMenu.evaluate((menu) => {
    const rect = menu.getBoundingClientRect();
    const background = getComputedStyle(menu).backgroundColor;
    const alpha = background.startsWith("rgba")
      ? Number(background.match(/,\s*([\d.]+)\)$/)?.[1])
      : 1;
    return {
      top: rect.top,
      bottom: rect.bottom,
      viewportHeight: window.innerHeight,
      position: getComputedStyle(menu).position,
      overflowY: getComputedStyle(menu).overflowY,
      alpha,
      inBody: menu.parentElement === document.body,
    };
  });
  expect(agentBounds.position).toBe("fixed");
  expect(agentBounds.overflowY).toBe("auto");
  expect(agentBounds.alpha).toBe(1);
  expect(agentBounds.inBody).toBe(true);
  expect(agentBounds.top).toBeGreaterThanOrEqual(0);
  expect(agentBounds.bottom).toBeLessThanOrEqual(agentBounds.viewportHeight);
  await capture(page, testInfo, "chat-agent-picker-867x650");
  await page.keyboard.press("Escape");
  await expect(agentMenu).toHaveCount(0);
  await expect(agentTrigger).toBeFocused();

  await agentTrigger.click();
  const agentMenuForSelection = page.getByRole("dialog", { name: "Options for Phoenix" });
  await agentMenuForSelection
    .getByRole("button", { name: "UI Review Agent 1 researcher", exact: true })
    .click();
  const selectedAgentTrigger = page.getByRole("button", {
    name: "Choose agent: UI Review Agent 1",
  });
  await expect(selectedAgentTrigger).toBeVisible();

  const composerProjectTrigger = page.getByRole("button", {
    name: "Composer project: No project",
  });
  await expect(composerProjectTrigger).toBeVisible();
  await composerProjectTrigger.click();
  const projectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: No project",
  });
  await expect(projectMenu).toBeVisible();
  await expect(projectMenu.getByRole("button", { name: /Security audit 2026/ })).toBeVisible();
  await expect(projectMenu.getByRole("button", { name: /Customer portal/ })).toHaveCount(0);
  await expect(projectMenu.getByRole("button", { name: "New standalone chat" })).toBeVisible();
  await expect(projectMenu.getByRole("button", { name: "New project" })).toBeVisible();
  const searchProjects = projectMenu.getByRole("searchbox", { name: "Search projects" });
  await searchProjects.fill("Customer");
  await expect(projectMenu.getByText("No assigned projects match that search.")).toBeVisible();
  await expect(projectMenu.getByRole("button", { name: /Customer portal/ })).toHaveCount(0);
  await searchProjects.fill("Security");
  await expect(projectMenu.getByRole("button", { name: /Security audit 2026/ })).toBeVisible();
  await searchProjects.fill("");
  await capture(page, testInfo, "chat-composer-project-picker-agent-scoped-867x650");
  const projectBounds = await projectMenu.evaluate((menu) => {
    const rect = menu.getBoundingClientRect();
    return {
      top: rect.top,
      bottom: rect.bottom,
      viewportHeight: window.innerHeight,
      position: getComputedStyle(menu).position,
    };
  });
  expect(projectBounds.position).toBe("fixed");
  expect(projectBounds.top).toBeGreaterThanOrEqual(0);
  expect(projectBounds.bottom).toBeLessThanOrEqual(projectBounds.viewportHeight);

  await projectMenu.getByRole("button", { name: /Security audit 2026/ }).click();
  await expect(
    page.getByRole("button", { name: "Composer project: Security audit 2026" }),
  ).toBeVisible();
  await expect(
    page
      .locator('[data-shell="project-context"]')
      .getByText("Security audit 2026", { exact: true }),
  ).toBeVisible();

  const selectedComposerProjectTrigger = page.getByRole("button", {
    name: "Composer project: Security audit 2026",
  });
  await selectedComposerProjectTrigger.click();
  const selectedComposerProjectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: Security audit 2026",
  });
  const selectedProjectRow = selectedComposerProjectMenu.getByRole("button", {
    name: "Security audit 2026 active",
  });
  await expect(selectedProjectRow).toHaveAttribute("aria-pressed", "true");
  await expect(
    selectedComposerProjectMenu.getByRole("button", {
      name: /New conversation in Security audit 2026/,
    }),
  ).toBeVisible();
  await capture(page, testInfo, "chat-composer-project-picker-selected-867x650");
  await selectedComposerProjectMenu
    .getByRole("button", { name: /New conversation in Security audit 2026/ })
    .click();
  await expect(
    page.getByRole("button", { name: "Composer project: Security audit 2026" }),
  ).toBeVisible();

  await selectedComposerProjectTrigger.click();
  await page
    .getByRole("dialog", { name: "Choose conversation project: Security audit 2026" })
    .getByRole("button", { name: "New standalone chat" })
    .click();
  await expect(
    page.getByRole("button", { name: "Composer project: No project" }),
  ).toBeVisible();

  const standaloneComposer = page.getByRole("textbox", { name: "Message the agent", exact: true });
  await standaloneComposer.fill("Start this conversation without a project.");
  const standaloneStreamPromise = page.waitForResponse(
    (response) =>
      response.request().method() === "POST" &&
      /\/api\/threads\/thr_[^/]+\/runs\/stream$/.test(new URL(response.url()).pathname),
  );
  await page.getByRole("button", { name: "Send message", exact: true }).click();
  const standaloneStream = await standaloneStreamPromise;
  expect(standaloneStream.status()).toBe(200);
  await expect.poll(() => threadCreationBodies.length).toBe(1);
  expect(threadCreationBodies.at(-1)?.workspace ?? null).toBeNull();
  await expect(
    page.locator("[data-message-id]").filter({ hasText: "The chat workspace is ready." }),
  ).toBeVisible({ timeout: 5000 });

  const standaloneProjectTrigger = page.getByRole("button", {
    name: "Composer project: No project",
  });
  await standaloneProjectTrigger.click();
  const moveToProjectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: No project",
  });
  await moveToProjectMenu.getByRole("button", { name: /Security audit 2026/ }).click();
  let projectMoveConfirmation = moveToProjectMenu.getByRole("group", {
    name: "Confirm conversation project change",
  });
  await expect(projectMoveConfirmation).toBeVisible();
  await expect(
    projectMoveConfirmation.getByText("Its messages stay in this conversation."),
  ).toBeVisible();
  await expect(projectMoveConfirmation.getByRole("button", { name: "Cancel" })).toBeInViewport();
  await expect(
    projectMoveConfirmation.getByRole("button", { name: "Move conversation" }),
  ).toBeInViewport();
  await expect(moveToProjectMenu.getByRole("button", { name: "New standalone chat" })).toHaveCount(0);
  await capture(page, testInfo, "chat-project-move-confirmation-867x650");
  await projectMoveConfirmation.getByRole("button", { name: "Cancel" }).click();
  await expect(projectMoveConfirmation).toHaveCount(0);
  await expect(standaloneProjectTrigger).toHaveAccessibleName("Composer project: No project");

  await moveToProjectMenu.getByRole("button", { name: /Security audit 2026/ }).click();
  projectMoveConfirmation = moveToProjectMenu.getByRole("group", {
    name: "Confirm conversation project change",
  });
  const moveToProjectResponse = page.waitForResponse(
    (response) =>
      response.request().method() === "POST" &&
      new URL(response.url()).pathname === "/api/threads/thr_ui_review/move",
  );
  await projectMoveConfirmation.getByRole("button", { name: "Move conversation" }).click();
  expect((await moveToProjectResponse).status()).toBe(200);
  expect(threadMoves.at(-1)?.project_id).toBe("project_security_audit");
  const projectScopedTrigger = page.getByRole("button", {
    name: "Composer project: Security audit 2026",
  });
  await expect(projectScopedTrigger).toBeVisible();

  await projectScopedTrigger.click();
  const moveToStandaloneMenu = page.getByRole("dialog", {
    name: "Choose conversation project: Security audit 2026",
  });
  await moveToStandaloneMenu
    .getByRole("button", { name: /No project.*standalone chat/ })
    .click();
  projectMoveConfirmation = moveToStandaloneMenu.getByRole("group", {
    name: "Confirm conversation project change",
  });
  const moveToStandaloneResponse = page.waitForResponse(
    (response) =>
      response.request().method() === "POST" &&
      new URL(response.url()).pathname === "/api/threads/thr_ui_review/move",
  );
  await projectMoveConfirmation.getByRole("button", { name: "Move conversation" }).click();
  expect((await moveToStandaloneResponse).status()).toBe(200);
  expect(threadMoves.at(-1)?.project_id).toBeNull();
  await expect(standaloneProjectTrigger).toBeVisible();

  await page.setViewportSize({ width: 320, height: 740 });
  await expectNoHorizontalOverflow(page, 320);
  const compactProjectTrigger = page.getByRole("button", {
    name: "Composer project: No project",
  });
  await compactProjectTrigger.click();
  const compactProjectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: No project",
  });
  await expect(compactProjectMenu.getByRole("button", { name: "New standalone chat" })).toBeVisible();
  const compactProjectBounds = await compactProjectMenu.evaluate((menu) => {
    const rect = menu.getBoundingClientRect();
    return { left: rect.left, right: rect.right, viewportWidth: window.innerWidth };
  });
  expect(compactProjectBounds.left).toBeGreaterThanOrEqual(0);
  expect(compactProjectBounds.right).toBeLessThanOrEqual(compactProjectBounds.viewportWidth);
  await page.keyboard.press("Escape");
  await expect(compactProjectMenu).toHaveCount(0);
  await page.setViewportSize({ width: 867, height: 650 });

  await selectedAgentTrigger.click();
  const selectedAgentMenu = page.getByRole("dialog", { name: "Options for UI Review Agent 1" });
  await selectedAgentMenu
    .getByRole("button", { name: "UI Review Agent 3 researcher", exact: true })
    .click();
  await page.getByRole("button", { name: "Composer project: No project" }).click();
  const errorProjectMenu = page.getByRole("dialog", {
    name: "Choose conversation project: No project",
  });
  await expect(
    errorProjectMenu.getByText("Projects for UI Review Agent 3 could not be loaded."),
  ).toBeVisible();
  await errorProjectMenu.getByRole("button", { name: "Retry" }).click();
  await expect(
    errorProjectMenu.getByText("No projects are assigned to UI Review Agent 3 yet."),
  ).toBeVisible();
  await expect(errorProjectMenu.getByRole("button", { name: /Customer portal/ })).toHaveCount(0);
  await expect(errorProjectMenu.getByRole("button", { name: /Security audit 2026/ })).toHaveCount(
    0,
  );
});
