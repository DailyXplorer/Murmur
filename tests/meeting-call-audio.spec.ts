import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { MIN_WINDOW } from "./windowSizes";
const fixture =
  "/tests/fixtures/settings-pages.html?meetings=1&lastSection=meetings";
for (const locale of ["en", "fr", "es", "it", "pt", "de"]) {
  test(`system audio is all apps until the user selects the call in ${locale}`, async ({
    page,
  }) => {
    const {
      meetings: { audioScope, permission },
    } = JSON.parse(
      readFileSync(
        new URL(
          `../src/i18n/locales/${locale}/translation.json`,
          import.meta.url,
        ),
        "utf8",
      ),
    ) as {
      meetings: {
        audioScope: {
          title: string;
          all: string;
          call: string;
          description: string;
        };
        permission: { title: string };
      };
    };
    await page.setViewportSize(MIN_WINDOW);
    await page.goto(fixture + "&lang=" + locale);
    await expect(page.getByText(audioScope.title, { exact: true })).toHaveCount(
      1,
    );
    await expect(page.getByText(permission.title, { exact: true })).toHaveCount(
      1,
    );
    await expect(page.getByText(audioScope.description)).not.toBeVisible();
    await page
      .getByRole("button", { name: audioScope.all, exact: true })
      .click();
    const choice = page.getByRole("option", {
      name: audioScope.call,
      exact: true,
    });
    await expect(choice).toBeVisible();
    if (process.env.MEETING_SHOTS) {
      await page.screenshot({
        path:
          process.env.MEETING_SHOTS + "/meeting-call-audio-" + locale + ".png",
      });
    }
    await choice.click();
    await expect(
      page.getByRole("button", { name: audioScope.call, exact: true }),
    ).toBeVisible();
    expect(
      await page.evaluate(() =>
        window.settingsPages.calls
          .filter((c) => c.command === "change_meeting_call_audio_only_setting")
          .map((c) => c.args),
      ),
    ).toEqual([{ enabled: true }]);
  });
}
test("a running Windows call keeps the scope it started with", async ({
  page,
}) => {
  await page.goto(fixture + "&platform=windows&meeting=recording");
  await expect(
    page.getByRole("button", { name: "All apps", exact: true }),
  ).toBeDisabled();
});
