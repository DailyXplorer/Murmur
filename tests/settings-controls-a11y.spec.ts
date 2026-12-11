import { expect, test } from "@playwright/test";

// Every Astryx Button carries an empty live region of its own, for its
// loading state; the status meant here is the one outside the buttons.
const OWN_STATUS = '[role="status"]:not(.astryx-button [role="status"])';

test("settings controls expose names and keyboard-operable roles", async ({
  page,
}) => {
  await page.goto("/tests/fixtures/production-settings-control-widths.html");

  const shortcutButton = () =>
    page.getByRole("button", {
      name: "Transcribe shortcut: Press keys...",
    });
  const shortcutStatus = page.locator(OWN_STATUS);

  await expect(shortcutButton()).toBeVisible();
  await expect(page.getByRole("button", { name: "Reset" })).toHaveCount(3);

  const expectEditorToOpenAndClose = async (activate: () => Promise<void>) => {
    await activate();
    await expect(shortcutStatus).toHaveText("Press keys...");

    await page.mouse.click(10, 10);
    await expect(shortcutStatus).toHaveCount(0);
  };

  await expectEditorToOpenAndClose(() => shortcutButton().click());
  await expectEditorToOpenAndClose(async () => {
    await shortcutButton().focus();
    await page.keyboard.press("Enter");
  });
  await expectEditorToOpenAndClose(async () => {
    await shortcutButton().focus();
    await page.keyboard.press("Space");
  });

  await page.goto("/tests/fixtures/accent-controls.html");
  await expect(
    page.getByRole("slider", { name: "Overlay size" }),
  ).toBeVisible();
});

test("the history limit and the audio player are named in the app language", async ({
  page,
}) => {
  await page.goto("/tests/fixtures/settings-pages.html?lang=fr");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Historique", exact: true })
    .click();

  await expect(
    page.getByRole("spinbutton", { name: "Limite d'historique" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Lire", exact: true }).first(),
  ).toBeVisible();
  await expect(
    page.getByRole("slider", { name: "Position de lecture" }).first(),
  ).toBeVisible();
});
