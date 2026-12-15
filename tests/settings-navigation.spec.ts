import { expect, test, type Page } from "@playwright/test";
import { DEFAULT_WINDOW } from "./windowSizes";

const fixture = "/tests/fixtures/settings-pages.html";
const section = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("button", { name, exact: true });

// At 1x Chromium can scroll through a fixed popup even when WebKit cannot.
test.use({ viewport: DEFAULT_WINDOW, deviceScaleFactor: 2 });

test("scrolling over an explanation moves the settings page", async ({
  page,
}) => {
  await page.goto(fixture + "?lastSection=transcription");
  const engine = page.getByRole("radiogroup", {
    name: "How Murmur transcribes",
  });
  await expect(
    engine.getByRole("radio", { name: /On this (Mac|PC)/ }),
  ).toBeEnabled();
  await engine.getByRole("button").first().hover();
  const bubble = page.getByRole("tooltip");
  await bubble.hover();
  await expect(bubble).toHaveCSS("opacity", "1");
  await expect(bubble).toBeVisible();

  const top = () => engine.evaluate((el) => el.getBoundingClientRect().top);
  const initial = await top();
  await page.mouse.wheel(0, 120);
  await expect.poll(top).toBeLessThan(initial - 50);
});

test("a new section starts at the top after scrolling the previous one", async ({
  page,
}) => {
  await page.goto(fixture + "?lastSection=transcription");
  const first = page.getByRole("radiogroup", {
    name: "How Murmur transcribes",
  });
  await first.hover();
  await page.mouse.wheel(0, 400);
  await expect(first).not.toBeInViewport();

  await section(page, "Advanced").click();
  await expect(
    page
      .getByRole("main", { name: "Advanced" })
      .getByRole("heading", { level: 2 })
      .first(),
  ).toBeInViewport();
});

test("the current page stays visible while the next section loads", async ({
  page,
}) => {
  let resume!: () => void;
  const waiting = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const history = "**/history/HistorySettings.tsx*";
  await page.route(history, async (route) => {
    await waiting;
    await route.continue();
  });
  await page.goto(fixture);
  const general = page.getByRole("main", { name: "General" });
  await expect(general).toBeVisible();
  const loading = page.waitForRequest(history);
  await section(page, "History").click();
  await loading;
  try {
    await expect(general).toBeVisible();
  } finally {
    resume();
  }
  await expect(
    page.getByRole("button", { name: "Delete entry" }).first(),
  ).toBeVisible();
});

test("shortcut rows share a keyboard layout read and refresh it on return", async ({
  page,
}) => {
  await page.goto(fixture);
  const reads = () =>
    page.evaluate(() =>
      window.settingsPages.calls
        .filter(
          ({ command }) =>
            command === "get_key_labels" ||
            command === "get_shortcut_registration_errors",
        )
        .map(({ command }) => command)
        .sort(),
    );
  const snapshot = ["get_key_labels", "get_shortcut_registration_errors"];
  await expect(page.getByRole("main", { name: "General" })).toBeVisible();
  await expect.poll(reads).toEqual(snapshot);
  await section(page, "Advanced").click();
  await expect(page.getByRole("main", { name: "Advanced" })).toBeVisible();
  await section(page, "General").click();
  await expect.poll(reads).toEqual([...snapshot, ...snapshot].sort());
});
