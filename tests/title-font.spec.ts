import { expect, test, type Locator } from "@playwright/test";

const fixture = "/tests/fixtures/settings-pages.html";

const fontFamily = (element: Locator) =>
  element.evaluate((node) => getComputedStyle(node).fontFamily);

test("section titles use Libre Franklin", async ({ page }) => {
  await page.goto(`${fixture}?lang=en`);
  const title = page.getByRole("heading", { level: 2 }).first();
  await expect(title).toBeVisible();
  expect(await fontFamily(title)).toMatch(/^"Libre Franklin Variable"/);
});

// Libre Franklin covers Vietnamese, so a Vietnamese title keeps the title
// font (the serif it replaced did not, and switched to the body font).
test("a Vietnamese meeting title keeps the title font", async ({ page }) => {
  await page.goto(`${fixture}?meetings=1`);
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Meetings", exact: true })
    .click();
  await page.getByRole("button", { name: /Point hebdo produit/ }).click();
  const title = page.getByLabel("Meeting title");

  expect(await fontFamily(title)).toMatch(/^"Libre Franklin Variable"/);
  await title.fill("Họp nhóm hàng tuần");
  expect(await fontFamily(title)).toMatch(/^"Libre Franklin Variable"/);
});

test("paste notifications use the heading and body fonts of Settings", async ({
  page,
}) => {
  await page.goto(`${fixture}?lang=en`);
  await expect(page.getByRole("navigation")).toBeVisible();
  await page.evaluate(() => window.settingsPages.emitPasteError());
  const title = page.getByText("Failed to paste text", { exact: true });
  const description = page.getByText(
    "Text could not be pasted into the active application.",
    { exact: true },
  );
  await expect(title).toBeVisible();
  await expect(description).toBeVisible();
  expect(await fontFamily(title)).toMatch(/^"Libre Franklin Variable"/);
  expect(await fontFamily(description)).toMatch(/^"Hubot Sans Variable"/);
});
