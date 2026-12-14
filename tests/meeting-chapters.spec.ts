import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { MIN_WINDOW } from "./windowSizes";

for (const locale of ["en", "fr", "it", "es", "de", "pt"]) {
  test(`a chapter takes the reader to its passage in ${locale}`, async ({
    page,
  }) => {
    const { meetings } = JSON.parse(
      readFileSync(
        new URL(
          `../src/i18n/locales/${locale}/translation.json`,
          import.meta.url,
        ),
        "utf8",
      ),
    ) as {
      meetings: {
        summary: { chapters: string };
        view: { tabs: { transcript: string } };
      };
    };
    await page.setViewportSize(MIN_WINDOW);
    await page.goto(
      `/tests/fixtures/settings-pages.html?meetings=1&lastSection=meetings&chapters=1&lang=${locale}`,
    );
    await page.getByRole("button", { name: /Point hebdo produit/ }).click();
    const chapters = page.getByRole("region", {
      name: meetings.summary.chapters,
    });
    await expect(chapters.getByRole("button")).toHaveCount(2);
    if (process.env.MEETING_SHOTS) {
      await page.screenshot({
        path: `${process.env.MEETING_SHOTS}/meeting-chapters-${locale}.png`,
      });
    }
    await chapters
      .getByRole("button", { name: /21:02.*Accompagnement/ })
      .click();
    await expect(
      page.getByRole("tab", { name: meetings.view.tabs.transcript }),
    ).toHaveAttribute("aria-selected", "true");
    const passage = page.getByText("Super, je préviens l'équipe support.");
    await expect(passage).toBeFocused();
    await expect(passage).toBeInViewport();
  });
}
