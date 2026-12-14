import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { MIN_WINDOW } from "./windowSizes";

for (const locale of ["en", "fr", "it", "es", "de", "pt"]) {
  test(`meeting language is confirmed separately from dictation in ${locale}`, async ({
    page,
  }) => {
    const { meetings, settings } = JSON.parse(
      readFileSync(
        new URL(
          `../src/i18n/locales/${locale}/translation.json`,
          import.meta.url,
        ),
        "utf8",
      ),
    ) as {
      meetings: {
        audio: { language: string; retranscribe: string };
        cancel: string;
      };
      settings: { general: { language: { auto: string } } };
    };
    await page.setViewportSize(MIN_WINDOW);
    await page.goto(
      `/tests/fixtures/settings-pages.html?meetings=1&lastSection=meetings&lang=${locale}&engine=local&dictation=fr`,
    );
    await page.getByRole("button", { name: /Point hebdo produit/ }).click();
    const caret = page.getByRole("button", {
      name: meetings.audio.language,
      exact: true,
    });
    await caret.click();
    const menu = page.getByRole("listbox");
    await expect(
      menu.getByRole("option", {
        name: settings.general.language.auto,
        exact: true,
      }),
    ).toBeVisible();
    if (process.env.MEETING_SHOTS) {
      await page.screenshot({
        path: `${process.env.MEETING_SHOTS}/meeting-language-${locale}.png`,
      });
    }
    // A meeting can use a language outside the local dictation model.
    const japanese = await page.evaluate(
      (lang) => new Intl.DisplayNames([lang], { type: "language" }).of("ja")!,
      locale,
    );
    await menu
      .getByRole("option", { name: new RegExp(`^${japanese}$`, "i") })
      .click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toContainText(new RegExp(japanese, "i"));
    await dialog
      .getByRole("button", { name: meetings.cancel, exact: true })
      .click();
    const relevant = () =>
      page.evaluate(() =>
        window.settingsPages.calls
          .filter(({ command }) =>
            [
              "retranscribe_meeting",
              "change_selected_language_setting",
              "get_retranscribe_languages",
            ].includes(command),
          )
          .map(({ command, args }) => ({ command, args })),
      );
    expect(await relevant()).toEqual([]);
    await caret.click();
    await menu
      .getByRole("option", {
        name: settings.general.language.auto,
        exact: true,
      })
      .click();
    await dialog
      .getByRole("button", { name: meetings.audio.retranscribe, exact: true })
      .click();
    await expect
      .poll(relevant)
      .toEqual([
        { command: "retranscribe_meeting", args: { id: 3, language: "auto" } },
      ]);
  });
}
