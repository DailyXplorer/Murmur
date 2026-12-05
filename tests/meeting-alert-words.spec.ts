import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { DEFAULT_WINDOW } from "./windowSizes";

const LOCALES = ["en", "fr", "es", "de", "it", "pt"];

const strings = (locale: string) =>
  JSON.parse(
    readFileSync(
      new URL(
        `../src/i18n/locales/${locale}/translation.json`,
        import.meta.url,
      ),
      "utf8",
    ),
  ) as {
    sidebar: { advanced: string };
    settings: {
      advanced: { meetingAlertWords: { label: string; description: string } };
    };
  };

const openAdvanced = async (page: Page, query = "", locale = "en") => {
  await page.goto(`/tests/fixtures/settings-pages.html${query}`);
  await page
    .getByRole("navigation")
    .getByRole("button", {
      name: strings(locale).sidebar.advanced,
      exact: true,
    })
    .click();
};

const field = (page: Page) =>
  page.getByRole("textbox", { name: "Muted meeting alerts" });

test("the alert words are saved on Enter, tidied and comma separated", async ({
  page,
}) => {
  await openAdvanced(page);
  await expect(field(page)).toHaveValue("");

  await field(page).fill(" Jane   Doe,, budget ,");
  expect(
    await page.evaluate(() => window.settingsPages.calls),
  ).not.toContainEqual(
    expect.objectContaining({ command: "change_meeting_alert_words_setting" }),
  );
  await field(page).press("Enter");

  expect(await page.evaluate(() => window.settingsPages.calls)).toContainEqual({
    command: "change_meeting_alert_words_setting",
    args: { words: ["Jane Doe", "budget"] },
  });
  await expect(field(page)).toHaveValue("Jane Doe, budget");
  expect(
    await page.evaluate(() => window.settingsPages.unhandledCommands),
  ).toEqual([]);
});

test("Enter that confirms an input method's text does not save", async ({
  page,
}) => {
  await openAdvanced(page);
  await field(page).fill("Zoé");
  await field(page).evaluate((input) =>
    input.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        isComposing: true,
        bubbles: true,
      }),
    ),
  );
  expect(
    await page.evaluate(() => window.settingsPages.calls),
  ).not.toContainEqual(
    expect.objectContaining({ command: "change_meeting_alert_words_setting" }),
  );
  await expect(field(page)).toHaveValue("Zoé");
  await field(page).press("Enter");
  expect(await page.evaluate(() => window.settingsPages.calls)).toContainEqual({
    command: "change_meeting_alert_words_setting",
    args: { words: ["Zoé"] },
  });
});

test("the field shows the words kept, not the ones the backend dropped", async ({
  page,
}) => {
  await openAdvanced(page);
  const many = Array.from({ length: 25 }, (_, n) => `word${n}`);
  await field(page).fill(many.join(", "));
  await field(page).press("Enter");
  await expect(field(page)).toHaveValue(many.slice(0, 20).join(", "));
});

test("the bubble says how muting and the alerts work", async ({ page }) => {
  await openAdvanced(page);
  const { description } = strings("en").settings.advanced.meetingAlertWords;
  await page.getByRole("button", { name: description }).click();
  await expect(page.getByRole("tooltip")).toHaveText(description);
});

test("there is no row where the sound cannot be muted", async ({ page }) => {
  await openAdvanced(page, "?callDetection=0");
  await expect(
    page.getByRole("checkbox", { name: "Start Hidden" }),
  ).toBeVisible();
  await expect(field(page)).toHaveCount(0);
});

for (const locale of LOCALES) {
  test(`the row's title fits (${locale})`, async ({ page }) => {
    await page.setViewportSize(DEFAULT_WINDOW);
    await openAdvanced(page, `?lang=${locale}`, locale);
    const title = page.locator("h3[title]").filter({
      hasText: strings(locale).settings.advanced.meetingAlertWords.label,
    });
    await expect(title).toBeVisible();
    expect(
      await title.evaluate((node) => node.scrollWidth <= node.clientWidth),
    ).toBe(true);
  });
}

for (const theme of ["light", "dark"] as const) {
  test(`the Advanced page with the row (${theme})`, async ({ page }) => {
    const outputDir = process.env.MURMUR_SCREENSHOT_DIR;
    test.skip(!outputDir, "Set MURMUR_SCREENSHOT_DIR to capture screenshots");
    await page.emulateMedia({ colorScheme: theme });
    await page.setViewportSize(DEFAULT_WINDOW);
    await openAdvanced(page, `?theme=${theme}`);
    await field(page).fill("Jane, budget");
    await field(page).press("Enter");
    await field(page).scrollIntoViewIfNeeded();
    await page.waitForTimeout(500);
    await page.screenshot({
      path: `${outputDir}/meeting-alert-words-${theme}.png`,
    });
  });
}
