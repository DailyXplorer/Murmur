import { expect, test } from "@playwright/test";

test.describe("raw dictation shortcut", () => {
  test("ships unbound in General settings, explains itself in its bubble, and can be bound and cleared", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/settings-pages.html?keyboard=qwerty");

    const row = page
      .locator("div")
      .filter({
        has: page.getByRole("heading", {
          name: "Raw dictation shortcut",
          exact: true,
        }),
      })
      .filter({ has: page.locator('[data-control="field"]') })
      .last();

    const field = row.getByRole("button", {
      name: "Raw dictation shortcut: Press keys...",
    });
    await expect(field).toHaveText("Not set");

    const explanation =
      "Dictates without custom words, text formatting, or AI cleanup. Uses the same hold and double-tap gestures as the transcribe shortcut.";
    await expect(row.getByText(explanation)).toHaveCount(0);
    await row.getByRole("button", { name: explanation }).click();
    await expect(page.getByRole("tooltip")).toHaveText(explanation);

    await field.click();
    await page.keyboard.press("Alt+Shift+Space");
    await expect(field).toHaveText("Option + Shift + Space");

    await row
      .getByRole("button", { name: "Reset: Raw dictation shortcut" })
      .click();
    await expect(field).toHaveText("Not set");
  });

  test("marks raw dictations as unprocessed in History", async ({ page }) => {
    await page.goto("/tests/fixtures/settings-pages.html?history=raw");
    await page
      .getByRole("navigation")
      .getByRole("button", { name: "History", exact: true })
      .click();

    await expect(page.getByText("um open quote hello")).toBeVisible();
    await expect(page.getByText("Dictated without processing.")).toBeVisible();
    // Only the cleaned entry has a "Show original transcript" toggle, not the raw one.
    await expect(
      page.getByRole("button", { name: "Show original transcript" }),
    ).toHaveCount(1);
  });
});
