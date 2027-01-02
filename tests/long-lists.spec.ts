import { expect, test, type Page } from "@playwright/test";

const fixture = "/tests/fixtures/settings-pages.html";

const openPage = async (page: Page, query: string, name: string) => {
  await page.goto(`${fixture}?${query}`);
  await page
    .getByRole("navigation")
    .getByRole("button", { name, exact: true })
    .click();
};

const area = (page: Page) => page.locator("[data-settings-scroll]");
const row = (page: Page, n: number) =>
  page
    .getByText(`Dictation number ${n}.`, { exact: true })
    .locator("xpath=ancestor::div[1]");
const copyIn = (page: Page, n: number) =>
  row(page, n).getByRole("button", { name: "Copy transcription" });

test.describe("a long history", () => {
  test.beforeEach(({ page }) =>
    openPage(page, "historyEntries=120", "History"),
  );

  test("draws the controls of its first rows, then of those near the screen", async ({
    page,
  }) => {
    // The 60 newest keep theirs, wherever the page is.
    await expect(copyIn(page, 1)).toBeVisible();
    await expect(row(page, 60).getByRole("button")).not.toHaveCount(0);
    await expect(row(page, 120).getByRole("button")).toHaveCount(0);

    await row(page, 120).scrollIntoViewIfNeeded();
    await expect(copyIn(page, 120)).toBeVisible();
    await expect(row(page, 120).getByRole("slider")).toBeVisible();

    await area(page).evaluate((element) => element.scrollTo(0, 0));
    await expect(row(page, 120).getByRole("button")).toHaveCount(0);
    await expect(row(page, 60).getByRole("button")).not.toHaveCount(0);
  });

  test("keeps its length while controls come and go", async ({ page }) => {
    await expect(row(page, 60).getByRole("button")).not.toHaveCount(0);
    const heightOf = (n: number) =>
      row(page, n).evaluate(
        (element) => element.getBoundingClientRect().height,
      );
    // Rows 60 and 119: neither is the first nor the last of the list, which
    // have one border fewer.
    expect(await heightOf(119)).toBe(await heightOf(60));
    const length = () => area(page).evaluate((element) => element.scrollHeight);
    const atRest = await length();
    await row(page, 120).scrollIntoViewIfNeeded();
    await expect(copyIn(page, 120)).toBeVisible();
    expect(await length()).toBe(atRest);
  });

  test("leaves its controls to a row the user clicked in", async ({ page }) => {
    await row(page, 120).scrollIntoViewIfNeeded();
    await row(page, 120)
      .getByRole("button", { name: "Save transcription" })
      .click();
    await area(page).evaluate((element) => element.scrollTo(0, 0));
    // The row above it lost its own: the page did move away.
    await expect(row(page, 119).getByRole("button")).toHaveCount(0);
    await expect(
      row(page, 120).getByRole("button", { name: "Remove from saved" }),
    ).toHaveCount(1);
  });

  test("leaves its controls to a row that holds the focus", async ({
    page,
  }) => {
    await row(page, 120).scrollIntoViewIfNeeded();
    const copy = copyIn(page, 120);
    await copy.focus();
    await area(page).evaluate((element) => element.scrollTo(0, 0));
    await expect(row(page, 119).getByRole("button")).toHaveCount(0);
    await expect(copy).toBeFocused();
  });
});

test.describe("a long transcript", () => {
  const openMeeting = async (page: Page, query = "turns=900") => {
    await openPage(page, query, "Meetings");
    await page.getByRole("button", { name: /Point hebdo produit/ }).click();
  };
  const turns = (page: Page) =>
    page.getByRole("list", { name: "Transcript" }).getByRole("listitem");

  test("is drawn whole, a part at a time", async ({ page }) => {
    await openMeeting(page);
    // What the first commit holds, before the browser draws anything else.
    const first = await page
      .getByRole("tab", { name: "Transcript" })
      .evaluate(async (tab: HTMLElement) => {
        const drawn = new Promise<number>((resolve) => {
          new MutationObserver((_, observer) => {
            const count = document.querySelectorAll("ol > li").length;
            if (count === 0) return;
            observer.disconnect();
            resolve(count);
          }).observe(document.body, { childList: true, subtree: true });
        });
        tab.click();
        return drawn;
      });
    expect(first).toBe(40);
    await expect(turns(page)).toHaveCount(900);
    await expect(turns(page).last()).toContainText("Turn number 900.");
  });

  test("a chapter opens at its turn, however far", async ({ page }) => {
    await openMeeting(page, "turns=900&chapters=1");
    await page.getByRole("button", { name: /Questions/ }).click();
    const passage = page.getByText("Turn number 900.", { exact: true });
    await expect(passage).toBeFocused();
    await expect(passage).toBeInViewport();
    await expect(turns(page)).toHaveCount(900);
  });

  test("a search opened at once finds the last turn", async ({ page }) => {
    await openMeeting(page);
    await page.getByRole("tab", { name: "Transcript" }).click();
    await page.getByRole("button", { name: "Search transcript" }).click();
    const search = page.getByRole("textbox", { name: "Search transcript" });
    await search.fill("number 900");
    await expect(page.locator("mark")).toHaveText("number 900");
    await expect(page.locator("mark")).toBeInViewport();
    await expect(turns(page)).toHaveCount(900);
    // Closing the search takes no turn away.
    await search.press("Escape");
    await expect(page.locator("mark")).toHaveCount(0);
    await expect(turns(page)).toHaveCount(900);
  });
});
