import { expect, test, type Page } from "@playwright/test";
const fixture = "/tests/fixtures/history-picker.html";
const result = (page: Page) => page.locator("html").getAttribute("data-result");
test.use({ viewport: { width: 560, height: 414 } });

for (const locale of ["en", "fr", "es", "pt", "it", "de"]) {
  test(`history keyboard navigation and original text in ${locale}`, async ({
    page,
  }) => {
    await page.goto(fixture + "?lang=" + locale);
    const input = page.getByRole("combobox");
    await expect(input).toBeFocused();
    await expect(page.locator("html")).toHaveAttribute("lang", locale);
    await expect(page.getByRole("option")).toHaveCount(50);
    const choice = page.getByRole("option", { selected: true });
    await expect(choice).toContainText("présentation");
    await input.press("ArrowDown");
    await expect(choice).toContainText("Merci pour");
    if (process.env.MEETING_SHOTS) {
      await page.screenshot({
        path: process.env.MEETING_SHOTS + "/history-picker-" + locale + ".png",
      });
    }
    await input.press("Tab");
    await expect(choice).toContainText("Merci euh");
    await input.press("ArrowUp");
    await input.press("Tab");
    await expect(choice).toContainText("présentation");
    await input.press("ArrowDown");
    await expect(choice).toContainText("Merci pour");
    await input.press("Tab");
    await input.press("Enter");
    await expect
      .poll(() => result(page))
      .toBe(JSON.stringify({ id: 49, raw: true, copy: false }));
  });
}
for (const platform of ["windows", "macos"]) {
  test(`search and copy without paste on ${platform}`, async ({ page }) => {
    await page.goto(fixture + "?platform=" + platform);
    const input = page.getByRole("combobox");
    await expect(page.getByRole("option")).toHaveCount(50);
    await input.fill("Merci");
    await expect(page.locator("html")).toHaveAttribute("data-waiting", "Merci");
    await expect(page.getByRole("option")).toHaveCount(0);
    await input.press("Enter");
    expect(await result(page)).toBeNull();
    await input.fill("livraison");
    await expect(page.getByRole("option")).toHaveCount(1);
    await page.evaluate(() => {
      window.dispatchEvent(new Event("finish-search"));
    });
    await expect(page.getByRole("option")).toHaveText(/livraison/);
    await input.press(platform === "windows" ? "Control+c" : "Meta+c");
    await expect
      .poll(() => result(page))
      .toBe(JSON.stringify({ id: 48, raw: false, copy: true }));
  });
}
test("Windows copy follows the C key on a non-Latin layout but ignores AltGr", async ({
  page,
}) => {
  await page.goto(fixture + "?platform=windows");
  const input = page.getByRole("combobox");
  await expect(page.getByRole("option")).toHaveCount(50);
  const event = { key: "с", code: "KeyC", ctrlKey: true };
  await input.dispatchEvent("keydown", { ...event, altKey: true });
  expect(await result(page)).toBeNull();
  await input.dispatchEvent("keydown", event);
  await expect
    .poll(() => result(page))
    .toBe(JSON.stringify({ id: 50, raw: false, copy: true }));
});

test("Escape from an empty result dismisses the picker", async ({ page }) => {
  await page.goto(fixture);
  const input = page.getByRole("combobox");
  await input.fill("unknown");
  await expect(page.getByText("No dictations found")).toBeVisible();
  await input.press("Escape");
  await expect
    .poll(() => result(page))
    .toBe(JSON.stringify({ id: null, raw: false, copy: false }));
});
