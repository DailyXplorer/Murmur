import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";

const fixture =
  "/tests/fixtures/settings-pages.html?meetings=1&lastSection=meetings";
for (const locale of ["en", "fr", "de", "pt", "it", "es"]) {
  test(`calendar access is opt-in in ${locale}`, async ({ page }) => {
    const {
      meetings: { calendar },
    } = JSON.parse(
      readFileSync(
        new URL(
          `../src/i18n/locales/${locale}/translation.json`,
          import.meta.url,
        ),
        "utf8",
      ),
    ) as { meetings: { calendar: { label: string; open: string } } };
    await page.goto(`${fixture}&lang=${locale}&calendarDenied`);
    const toggle = page.getByRole("switch", { name: calendar.label });
    await expect(toggle).not.toBeChecked();
    await toggle.click({ force: true });
    const open = page.getByRole("button", { name: calendar.open });
    await expect(open).toBeVisible();
    await expect(toggle).not.toBeChecked();
    await open.click();
    expect(
      await page.evaluate(() =>
        window.settingsPages.calls.some(
          ({ command }) => command === "open_calendar_privacy_settings",
        ),
      ),
    ).toBe(true);
    if (process.env.MEETING_SHOTS) {
      await page.screenshot({
        path: `${process.env.MEETING_SHOTS}/meeting-calendar-${locale}.png`,
      });
    }
  });
}

test("a grant can be switched off and the row is absent on Windows", async ({
  page,
}) => {
  await page.goto(fixture);
  const toggle = page.getByRole("switch", { name: "Use my calendar" });
  await toggle.click({ force: true });
  await expect(toggle).toBeChecked();
  await toggle.click({ force: true });
  await expect(toggle).not.toBeChecked();
  await page.goto(fixture + "&platform=windows");
  await expect(
    page.getByRole("button", { name: /Point hebdo produit/ }),
  ).toBeVisible();
  await expect(toggle).toHaveCount(0);
});

test("calendar titles appear in the live meeting and the list", async ({
  page,
}) => {
  await page.goto(fixture + "&meeting=recording&calendar");
  await page.getByRole("button", { name: /Weekly briefing/ }).click();
  await expect(
    page.getByRole("heading", { name: "Weekly briefing" }),
  ).toBeVisible();
});

test("a sole invitee is suggested and never accepted on open", async ({
  page,
}) => {
  await page.goto(fixture + "&calendar");
  await page.getByRole("button", { name: /Point hebdo produit/ }).click();
  await page.getByRole("tab", { name: "Transcript" }).click();
  await page.getByRole("button", { name: "Rename speakers" }).click();
  const dialog = page.getByRole("dialog");
  const field = dialog.getByRole("textbox", { name: "Name for Speaker 2" });
  await expect(field).toHaveValue("Speaker 2");
  const save = dialog.getByRole("button", { name: "Save" });
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: /Jane Doe/ }).click();
  await expect(field).toHaveValue("Jane Doe");
  await expect(
    dialog.getByRole("textbox", { name: "Name for Me" }),
  ).toHaveValue("Me");
  await save.click();
  await expect(dialog).toHaveCount(0);
  expect(
    await page.evaluate(() =>
      window.settingsPages.calls
        .filter(({ command }) => command === "rename_speaker")
        .map((c) => c.args),
    ),
  ).toEqual([{ id: 3, key: "s1", name: "Jane Doe" }]);
});
