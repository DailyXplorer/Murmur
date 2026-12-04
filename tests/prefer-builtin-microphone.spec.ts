import { expect, test } from "@playwright/test";

test.describe("prefer built-in microphone setting", () => {
  test("is on by default, toggles cleanly, and disables when a specific mic is chosen", async ({
    page,
  }) => {
    await page.goto("/tests/fixtures/settings-pages.html");

    const toggle = page.getByRole("checkbox", {
      name: "Prefer built-in microphone",
    });
    await expect(toggle).toBeVisible();
    await expect(toggle).toBeEnabled();
    await expect(toggle).toBeChecked();

    await toggle.uncheck({ force: true });
    await expect(toggle).not.toBeChecked();
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.settingsPages.calls
            .filter((call) => call.command === "set_prefer_builtin_microphone")
            .map((call) => call.args),
        ),
      )
      .toEqual([{ enabled: false }]);

    await toggle.check({ force: true });
    await expect(toggle).toBeChecked();
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.settingsPages.calls
            .filter((call) => call.command === "set_prefer_builtin_microphone")
            .map((call) => call.args),
        ),
      )
      .toEqual([{ enabled: false }, { enabled: true }]);

    // Choosing a specific microphone disables the toggle; returning to Default re-enables it.
    const micDropdown = page.getByRole("button", { name: "Default" }).first();
    await micDropdown.click();
    await page.getByRole("option", { name: "Built-in Microphone" }).click();
    await expect(toggle).toBeDisabled();
    await expect(toggle).toBeChecked();

    await page.getByRole("button", { name: "Reset: Microphone" }).click();
    await expect(toggle).toBeEnabled();
    await expect(toggle).toBeChecked();
  });
});
