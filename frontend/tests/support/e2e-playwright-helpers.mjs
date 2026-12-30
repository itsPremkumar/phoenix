import { expect } from "@playwright/test";

export async function openWorkspacePage(page, fixture) {
  await page.goto(fixture.frontend_url, { waitUntil: "domcontentloaded" });
  const email = page.getByLabel("Email", { exact: true });
  const start = page.getByRole("button", { name: "Start standalone conversation", exact: true });
  await expect(email.or(start).first()).toBeVisible();
  if (await email.isVisible()) {
    await email.fill(fixture.account.email);
    await page.getByLabel("Password", { exact: true }).fill(fixture.account.password);
    await page.getByRole("button", { name: /^(Create account and sign in|Sign in)$/ }).click();
  }
  await expect(start).toBeVisible();
}

export async function clickAndWaitForPostResponse(page, target, pathnameMatch) {
  const [response] = await Promise.all([
    page.waitForResponse((candidate) => {
      if (candidate.request().method() !== "POST") return false;
      const pathname = new URL(candidate.url()).pathname;
      return pathnameMatch instanceof RegExp
        ? pathnameMatch.test(pathname)
        : pathname === pathnameMatch;
    }),
    target.click(),
  ]);
  return response;
}

export async function expectNoHorizontalOverflow(page, width) {
  const dimensions = await page.evaluate(() => ({
    viewport: window.innerWidth,
    document: document.documentElement.scrollWidth,
  }));
  expect(dimensions.viewport).toBe(width);
  expect(dimensions.document, `page width at ${width}px`).toBeLessThanOrEqual(width);
}

export async function expectChatControlsInViewport(page, composer, width) {
  await expectNoHorizontalOverflow(page, width);
  await expect(composer).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Start new conversation", exact: true }),
  ).toBeInViewport({ ratio: 0.9 });
  await expect(page.getByRole("button", { name: "Toggle the chat inspector" })).toBeInViewport({
    ratio: 0.9,
  });
}

export async function signOut(page) {
  await page.getByRole("button", { name: /Operator profile/ }).click();
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Sign in to Phoenix", exact: true }),
  ).toBeVisible();
}
