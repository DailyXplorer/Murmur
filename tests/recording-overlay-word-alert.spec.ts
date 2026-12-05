import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import {
  dispatch,
  entranceFinished,
  fitCopyWindow,
  openOverlay,
} from "./overlayHarness";

const outputDir = process.env.MURMUR_SCREENSHOT_DIR;
const DESKTOP = { light: "rgb(236 236 240)", dark: "rgb(30 30 34)" };

const labels = (locale: string) => {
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
    note: tray.overlayWordHeard.replace("{{word}}", "Jane"),
    unmute: tray.overlayUnmute,
  };
};

test("the alert's Unmute brings the meeting's sound back", async ({ page }) => {
  await openOverlay(page);
  const english = labels("en");
  expect(english.note).toBe("Someone said “Jane”");

  await dispatch(page, "show-overlay-word-alert", english);
  const unmute = page.getByRole("button", { name: "Unmute", exact: true });
  await expect(unmute).toBeVisible();
  await expect(unmute).toHaveAccessibleDescription(english.note);
  // The overlay never takes the focus: a status region reads the alert out.
  await expect(page.getByRole("status")).toContainText(english.note);
  await expect
    .poll(() => page.evaluate(() => window.overlayHarness.copyFits().length))
    .toBeGreaterThan(0);

  await unmute.click();
  await expect
    .poll(() => page.evaluate(() => window.overlayHarness.muteCalls()))
    .toEqual([false]);
});

test("a dismissal or a dictation takes the alert away", async ({ page }) => {
  await openOverlay(page);
  const english = labels("en");
  const unmute = page.getByRole("button", { name: english.unmute });

  await dispatch(page, "show-overlay-word-alert", english);
  await expect(unmute).toBeVisible();
  await dispatch(page, "hide-overlay");
  await expect(unmute).toHaveCount(0);

  await dispatch(page, "show-overlay-word-alert", english);
  await expect(unmute).toBeVisible();
  await dispatch(page, "show-overlay", "recording");
  await expect(unmute).toHaveCount(0);
  expect(await page.evaluate(() => window.overlayHarness.muteCalls())).toEqual(
    [],
  );
});

for (const locale of ["fr", "es", "de", "it", "pt"]) {
  test(`the alert reads in ${locale}`, async ({ page }) => {
    await openOverlay(page);
    const strings = labels(locale);
    await dispatch(page, "show-overlay-word-alert", strings);
    await expect(
      page.getByRole("button", { name: strings.unmute, exact: true }),
    ).toHaveAccessibleDescription(strings.note);
  });
}

test.describe("word alert screenshots", () => {
  test.skip(!outputDir, "Set MURMUR_SCREENSHOT_DIR to capture screenshots");
  test.use({ deviceScaleFactor: 2 });

  for (const locale of ["en", "fr"]) {
    for (const theme of ["light", "dark"] as const) {
      test(`${locale} ${theme}`, async ({ page }) => {
        await page.emulateMedia({ colorScheme: theme });
        await openOverlay(page);
        await page.evaluate(
          (background) => (document.body.style.background = background),
          DESKTOP[theme],
        );
        await page.evaluate(() => document.fonts.ready);
        const strings = labels(locale);
        await dispatch(page, "show-overlay-word-alert", strings);
        await expect(
          page.getByRole("button", { name: strings.unmute, exact: true }),
        ).toBeVisible();
        await entranceFinished(page);
        await fitCopyWindow(page);
        await page.mouse.move(0, 0);
        await page.screenshot({
          path: `${outputDir}/overlay-word-alert-${locale}-${theme}.png`,
        });
      });
    }
  }
});
