import { expect, test, type Page } from "@playwright/test";

const openTranscription = async (page: Page) => {
  await page.goto("/tests/fixtures/settings-pages.html");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Transcription", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Custom words", exact: true }),
  ).toBeVisible();
};

test("import previews words to add, skips duplicates, and merges on confirm", async ({
  page,
}) => {
  await openTranscription(page);

  await page.evaluate(() => {
    window.settingsPages.setCustomWordsImportResult({
      added: ["Codex", "Parakeet Ultra"],
      duplicate_count: 2,
      skipped_limit_count: 1,
      file_word_count: 5,
    });
  });

  await page.getByRole("button", { name: "Import", exact: true }).click();

  const dialog = page.getByRole("dialog", { name: "Import custom words" });
  await expect(dialog).toBeVisible();
  await expect(
    dialog.getByText("2 words will be added to your custom words."),
  ).toBeVisible();
  await expect(
    dialog.getByText("2 words already in your list will be skipped."),
  ).toBeVisible();
  await expect(
    dialog.getByText("1 word will be skipped due to the 200-word limit."),
  ).toBeVisible();
  await expect(dialog.getByText("Codex", { exact: true })).toBeVisible();
  await expect(
    dialog.getByText("Parakeet Ultra", { exact: true }),
  ).toBeVisible();

  // Cancelling closes the dialog without saving.
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const updatesAfterCancel = await page.evaluate(() =>
    window.settingsPages.calls.filter(
      ({ command }) => command === "update_custom_words",
    ),
  );
  expect(updatesAfterCancel).toEqual([]);

  // Confirming merges the previewed words into the existing list without duplicates.
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Import", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  await expect(
    page.getByRole("button", { name: "Remove Codex" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Remove Parakeet Ultra" }),
  ).toBeVisible();
  await expect(page.getByText("Imported 2 custom words")).toBeVisible();

  const updates = await page.evaluate(() =>
    window.settingsPages.calls
      .filter(({ command }) => command === "update_custom_words")
      .map(({ args }) => args),
  );
  expect(updates).toEqual([
    {
      words: ["Murmur", "Tauri", "Playwright", "Codex", "Parakeet Ultra"],
    },
  ]);
});

test("import handles duplicates-only, empty, cancelled, and invalid files", async ({
  page,
}) => {
  await openTranscription(page);

  await page.evaluate(() => {
    window.settingsPages.setCustomWordsImportResult({
      added: [],
      duplicate_count: 3,
      skipped_limit_count: 0,
      file_word_count: 3,
    });
  });
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(
    page.getByText("All words in this file are already in your list."),
  ).toBeVisible();

  await page.evaluate(() => {
    window.settingsPages.setCustomWordsImportResult({
      added: [],
      duplicate_count: 0,
      skipped_limit_count: 0,
      file_word_count: 0,
    });
  });
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(
    page.getByText("This file contains no custom words."),
  ).toBeVisible();

  await page.evaluate(() => {
    window.settingsPages.setCustomWordsImportResult({
      error: "unsupported_version",
    });
  });
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(
    page.getByText("This custom words file version isn't supported."),
  ).toBeVisible();

  await page.evaluate(() => {
    window.settingsPages.setCustomWordsImportResult({ error: "too_large" });
  });
  await page.getByRole("button", { name: "Import", exact: true }).click();
  await expect(
    page.getByText("That file is too large to be a custom words list."),
  ).toBeVisible();
});

test("export saves custom words and disables when the list is empty", async ({
  page,
}) => {
  await openTranscription(page);

  const exportButton = page.getByRole("button", {
    name: "Export",
    exact: true,
  });
  await expect(exportButton).toBeEnabled();
  await exportButton.click();
  await expect(page.getByText("Exported 3 custom words")).toBeVisible();

  // Removing all custom words disables Export.
  for (const word of ["Murmur", "Tauri", "Playwright"]) {
    await page.getByRole("button", { name: `Remove ${word}` }).click();
  }
  await expect(exportButton).toBeDisabled();
});
