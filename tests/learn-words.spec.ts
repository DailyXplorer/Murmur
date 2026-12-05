import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { dispatch, openOverlay } from "./overlayHarness";

const learnWordsRow = (page: Page) =>
  page
    .locator("div")
    .filter({
      has: page.getByRole("heading", { name: "Learn from edits", exact: true }),
    })
    .filter({ has: page.locator('[aria-haspopup="listbox"]') })
    .last();

const picker = (page: Page) =>
  learnWordsRow(page).locator('[aria-haspopup="listbox"]');

const suggestionLabels = (locale: string, word: string) => {
  const { tray } = JSON.parse(
    readFileSync(
      new URL(
        `../src/i18n/locales/${locale}/translation.json`,
        import.meta.url,
      ),
      "utf8",
    ),
  ) as { tray: Record<string, string> };
  return {
    word,
    prompt: tray.overlaySuggestWord.replace("{{word}}", word),
    add: tray.overlayAddWord,
    added: tray.overlayAddedWord,
    dismiss: tray.overlayDismissWord,
  };
};

test.describe("Learn from edits setting", () => {
  test("defaults to Suggest under Custom words and saves mode changes", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/settings-pages.html");
    await page
      .getByRole("navigation")
      .getByRole("button", { name: "Transcription", exact: true })
      .click();

    await expect(picker(page)).toHaveText("Suggest");
    await expect(picker(page)).toBeEnabled();

    const customWords = await page
      .getByRole("heading", { name: "Custom words", exact: true })
      .boundingBox();
    const row = await learnWordsRow(page).boundingBox();
    expect(row!.y, "below Custom words").toBeGreaterThan(customWords!.y);

    await picker(page).click();
    await expect(page.getByRole("option")).toHaveText([
      "Suggest",
      "Add automatically",
      "Off",
    ]);

    await page
      .getByRole("option", { name: "Add automatically", exact: true })
      .click();
    await expect(picker(page)).toHaveText("Add automatically");

    await picker(page).click();
    await page.getByRole("option", { name: "Off", exact: true }).click();
    await expect(picker(page)).toHaveText("Off");

    const writes = await page.evaluate(() =>
      window.settingsPages.calls
        .filter((call) => call.command === "change_learn_words_mode_setting")
        .map((call) => call.args),
    );
    expect(writes).toEqual([{ mode: "auto" }, { mode: "off" }]);
    expect(
      await page.evaluate(() => window.settingsPages.unhandledCommands),
    ).toEqual([]);
  });
});

test.describe("word suggestion overlay pill", () => {
  test("Add accepts the suggested word once and transitions to Added", async ({
    page,
  }) => {
    await openOverlay(page);
    const labels = suggestionLabels("en", "Murmur");

    await dispatch(page, "show-overlay-word-suggestion", labels);
    const addButton = page.getByRole("button", {
      name: labels.add,
      exact: true,
    });
    const dismissButton = page.getByRole("button", {
      name: labels.dismiss,
      exact: true,
    });
    await expect(addButton).toBeVisible();
    await expect(addButton).toHaveAccessibleDescription(labels.prompt);
    await expect(dismissButton).toBeVisible();
    await expect
      .poll(() => page.evaluate(() => window.overlayHarness.copyFits().length))
      .toBeGreaterThan(0);

    await addButton.click();
    await expect(
      page.getByRole("button", { name: labels.added, exact: true }),
    ).toBeVisible();
    await expect(dismissButton).toHaveCount(0);
    await expect
      .poll(() =>
        page.evaluate(() => window.overlayHarness.wordSuggestionCalls()),
      )
      .toEqual(["accept_word_suggestion Murmur"]);
  });

  test("Dismiss rejects the suggested word and recording replaces the pill", async ({
    page,
  }) => {
    await openOverlay(page);
    const labels = suggestionLabels("en", "Murmur");

    await dispatch(page, "show-overlay-word-suggestion", labels);
    await page
      .getByRole("button", { name: labels.dismiss, exact: true })
      .click();
    await expect
      .poll(() =>
        page.evaluate(() => window.overlayHarness.wordSuggestionCalls()),
      )
      .toEqual(["dismiss_word_suggestion Murmur"]);

    await dispatch(page, "show-overlay-word-suggestion", labels);
    await expect(
      page.getByRole("button", { name: labels.add, exact: true }),
    ).toBeVisible();
    await dispatch(page, "show-overlay", "recording");
    await expect(
      page.getByRole("button", { name: labels.add, exact: true }),
    ).toHaveCount(0);
  });
});
