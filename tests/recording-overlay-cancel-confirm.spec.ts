import { expect, test, type Locator, type Page } from "@playwright/test";
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import {
  dispatch,
  entranceFinished,
  LIVE_TEXT_WINDOW,
  openOverlay,
} from "./overlayHarness";

const CONFIRM_EVENT = "dictation-cancel-confirm";
const LIVE_TEXT_EVENT = "dictation-live-text";
const PROMPT = "Press Escape again to cancel";

const localesDir = fileURLToPath(
  new URL("../src/i18n/locales/", import.meta.url),
);
const confirmPromptsByLocale = readdirSync(localesDir).map((locale) => {
  const { tray, keyNames } = JSON.parse(
    readFileSync(`${localesDir}${locale}/translation.json`, "utf8"),
  ) as {
    tray: Record<string, string>;
    keyNames: Record<string, string>;
  };
  return {
    locale,
    prompt: tray.overlayConfirmCancel.replace("{{shortcut}}", keyNames.escape),
  };
});

const WIDE_FONT = `.ov-stage {
  font-family: Verdana, "DejaVu Sans", sans-serif !important;
  letter-spacing: 0.08em;
}`;

const capsule = (page: Page) => page.locator(".ov-capsule");
const confirmLabel = (page: Page) => page.locator(".ov-cancel-confirm");

const box = (locator: Locator) =>
  locator.evaluate((element) => {
    const { left, right, width, height } = element.getBoundingClientRect();
    return { left, right, width, height };
  });

const record = async (page: Page) => {
  await page.setViewportSize(LIVE_TEXT_WINDOW);
  await openOverlay(page);
  await page.evaluate(() => document.fonts.ready);
  await dispatch(page, "show-overlay", "recording");
  await dispatch(page, "recording-ready");
  await expect(capsule(page)).toHaveClass(/live/);
  await entranceFinished(page);
};

test("cancel confirmation shows beside the recording orb and clears back to the orb", async ({
  page,
}) => {
  await record(page);
  expect((await box(capsule(page))).width).toBe(34);

  await dispatch(page, CONFIRM_EVENT, PROMPT);
  const status = page.getByRole("status");
  await expect(status).toHaveText(PROMPT);
  await expect(capsule(page)).toHaveClass(
    "ov-capsule ov-dictation live with-text",
  );
  await expect(page.locator(".ov-orb-ring")).toHaveCount(1);

  const expanded = await box(capsule(page));
  expect(expanded.height).toBe(34);
  expect(expanded.width).toBeGreaterThan(180);
  expect(expanded.width).toBeLessThanOrEqual(440);
  expect(expanded.left + expanded.right).toBeCloseTo(LIVE_TEXT_WINDOW.width, 1);

  // Clearing returns cleanly to the 34-point orb.
  await dispatch(page, CONFIRM_EVENT, null);
  await expect(confirmLabel(page)).toHaveCount(0);
  await expect(capsule(page)).toHaveClass("ov-capsule ov-dictation live");
  expect((await box(capsule(page))).width).toBe(34);
});

test("cancel confirmation temporarily replaces live text and restores the latest words when cleared", async ({
  page,
}) => {
  await record(page);
  await dispatch(page, LIVE_TEXT_EVENT, "Bonjour");
  await expect(page.locator(".ov-live-words")).toHaveText("Bonjour");

  await dispatch(page, CONFIRM_EVENT, PROMPT);
  await expect(confirmLabel(page)).toHaveText(PROMPT);
  await expect(page.locator(".ov-live-text")).toHaveCount(0);

  // Live text updates that arrive during the prompt are kept for when it clears.
  await dispatch(page, LIVE_TEXT_EVENT, "Bonjour à tous");
  await expect(confirmLabel(page)).toHaveText(PROMPT);

  await dispatch(page, CONFIRM_EVENT, null);
  await expect(confirmLabel(page)).toHaveCount(0);
  await expect(page.locator(".ov-live-words")).toHaveText("Bonjour à tous");
});

test("stopping a recording clears the cancel confirmation, and transcribing can ask at full opacity", async ({
  page,
}) => {
  await record(page);
  await dispatch(page, CONFIRM_EVENT, PROMPT);
  await expect(confirmLabel(page)).toHaveText(PROMPT);

  await dispatch(page, "show-overlay", "transcribing");
  await expect(capsule(page)).toHaveClass("ov-capsule ov-dictation processing");
  await expect(confirmLabel(page)).toHaveCount(0);

  await dispatch(page, CONFIRM_EVENT, PROMPT);
  await expect(confirmLabel(page)).toHaveText(PROMPT);
  expect(
    await confirmLabel(page).evaluate((el) => getComputedStyle(el).opacity),
  ).toBe("1");

  await dispatch(page, "hide-overlay");
  await expect(page.locator(".ov-stage")).toHaveCount(0);
});

test("cancel confirmation is ignored when no dictation is showing", async ({
  page,
}) => {
  await page.setViewportSize(LIVE_TEXT_WINDOW);
  await openOverlay(page);

  await dispatch(page, CONFIRM_EVENT, PROMPT);
  await expect(page.locator(".ov-stage")).toHaveCount(0);

  await dispatch(page, "show-overlay-cancelled", {
    note: "Dictation cancelled",
    restore: "Restore",
  });
  await dispatch(page, CONFIRM_EVENT, PROMPT);
  await expect(page.getByRole("button", { name: "Restore" })).toBeVisible();
  await expect(confirmLabel(page)).toHaveCount(0);
});

for (const { locale, prompt } of confirmPromptsByLocale) {
  for (const font of ["app font", "wide font"] as const) {
    test(`the ${locale} cancel confirmation fits on one line in the ${font}`, async ({
      page,
    }) => {
      await record(page);
      if (font === "wide font") await page.addStyleTag({ content: WIDE_FONT });
      await page.evaluate(() => document.fonts.ready);

      await dispatch(page, CONFIRM_EVENT, prompt);
      const label = confirmLabel(page);
      await expect(label).toHaveText(prompt);

      const fit = await label.evaluate((el) => {
        const pill = el.closest(".ov-capsule")!.getBoundingClientRect();
        return {
          truncated: el.scrollWidth > el.clientWidth,
          pillHeight: Math.round(pill.height),
          insideWindow:
            pill.left >= 0 &&
            pill.right <= window.innerWidth &&
            pill.top >= 0 &&
            pill.bottom <= window.innerHeight,
        };
      });
      expect(fit, prompt).toEqual({
        truncated: false,
        pillHeight: 34,
        insideWindow: true,
      });
    });
  }
}
