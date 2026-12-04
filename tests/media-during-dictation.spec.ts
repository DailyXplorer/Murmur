import { expect, test, type Page } from "@playwright/test";

const openGeneral = async (page: Page, query = "") => {
  await page.goto(`/tests/fixtures/settings-pages.html${query}`);
  await expect(page.getByRole("navigation")).toBeVisible();
};

test("lets macOS users choose off, pause media, or lower volume", async ({
  page,
}) => {
  await openGeneral(page);

  const heading = page.getByRole("heading", {
    level: 3,
    name: "Media while dictating",
  });
  await expect(heading).toBeVisible();

  const row = heading.locator("xpath=ancestor::div[3]");
  const trigger = row.getByRole("button", { name: "Off", exact: true });
  await expect(trigger).toBeVisible();

  await trigger.click();
  await expect(page.getByRole("option", { name: "Off" })).toBeVisible();
  await expect(page.getByRole("option", { name: "Pause media" })).toBeVisible();
  await expect(
    page.getByRole("option", { name: "Lower volume" }),
  ).toBeVisible();

  await page.getByRole("option", { name: "Pause media" }).click();
  await expect(
    row.getByRole("button", { name: "Pause media", exact: true }),
  ).toBeVisible();

  await row.getByRole("button", { name: "Pause media", exact: true }).click();
  await page.getByRole("option", { name: "Lower volume" }).click();
  await expect(
    row.getByRole("button", { name: "Lower volume", exact: true }),
  ).toBeVisible();

  const calls = await page.evaluate(() => window.settingsPages.calls);
  expect(calls).toContainEqual({
    command: "change_media_during_dictation_setting",
    args: { mode: "pause" },
  });
  expect(calls).toContainEqual({
    command: "change_media_during_dictation_setting",
    args: { mode: "lower_volume" },
  });
  expect(
    await page.evaluate(() => window.settingsPages.unhandledCommands),
  ).toEqual([]);
});

test("is hidden on Windows", async ({ page }) => {
  await openGeneral(page, "?platform=windows");

  await expect(
    page.getByRole("heading", { level: 3, name: "Media while dictating" }),
  ).toHaveCount(0);
});
