import { expect, test, type Locator, type Page } from "@playwright/test";
import { DEFAULT_WINDOW } from "./windowSizes";

const ACCENTS = ["pink", "blue", "green", "yellow", "orange", "red"];
const THEMES = ["light", "dark"] as const;

test.use({ viewport: DEFAULT_WINDOW });

const open = async (page: Page, query: string, theme: string) => {
  await page.emulateMedia({ colorScheme: theme as "light" | "dark" });
  await page.goto(
    `/tests/fixtures/settings-pages.html?theme=${theme}&${query}`,
  );
};

const footer = (page: Page) =>
  page
    .locator("div.border-t", {
      has: page.getByText("v1.3.7", { exact: true }),
    })
    .last();

const colours = (element: Locator) =>
  element.evaluate((node) => {
    const style = getComputedStyle(node);
    return {
      background: style.backgroundColor,
      color: style.color,
      // Astryx draws focus as an outline; "none" means no ring at all.
      ring:
        style.outlineStyle !== "none"
          ? `${style.outlineStyle} ${style.outlineColor}`
          : style.boxShadow,
    };
  });

const commands = (page: Page) =>
  page.evaluate(() => window.settingsPages.calls.map(({ command }) => command));

test("the footer follows the update checks the backend runs", async ({
  page,
}) => {
  await open(page, "", "light");
  const check = page.getByRole("button", { name: "Check for updates" });
  await expect(check).toBeVisible();

  await page.evaluate(() => window.settingsPages.emitUpdateStatus("1.9.0"));
  await expect(
    page.getByRole("button", { name: "Update available" }),
  ).toBeVisible();

  await page.evaluate(() => window.settingsPages.emitUpdateStatus(null));
  await expect(check).toBeVisible();
  expect(await commands(page)).not.toContain("plugin:updater|check");
});

test("a check the user asks for says when Murmur is up to date", async ({
  page,
}) => {
  await open(page, "", "light");
  await page.getByRole("button", { name: "Check for updates" }).click();
  await expect(footer(page).getByText("Up to date")).toBeVisible();
  expect(await commands(page)).toContain("check_for_updates");
});

test("a check the user asks for shows an update the footer missed", async ({
  page,
}) => {
  await open(page, "missedUpdate=1", "light");
  await page.getByRole("button", { name: "Check for updates" }).click();
  await expect(
    page.getByRole("button", { name: "Update available" }),
  ).toBeVisible();
});

for (const theme of THEMES) {
  for (const accent of ACCENTS) {
    test(`the update shows as an accent pill (${accent}, ${theme})`, async ({
      page,
    }) => {
      await open(page, `update=1&accent=${accent}`, theme);
      const pill = page.getByRole("button", { name: "Update available" });
      await expect(pill).toBeVisible();
      // The accent fill of a filled Astryx button: the selected sidebar
      // item is a neutral grey since the redesign.
      const accentFill = await page.evaluate(() => {
        const probe = document.createElement("span");
        probe.style.backgroundColor = "var(--color-accent)";
        probe.style.color = "var(--color-on-accent)";
        document.body.append(probe);
        const style = getComputedStyle(probe);
        const result = {
          background: style.backgroundColor,
          color: style.color,
        };
        probe.remove();
        return result;
      });

      await expect
        .poll(async () => {
          const ours = await colours(pill);
          const theirs = accentFill;
          return [ours.background, ours.color].join(" on ") ===
            [theirs.background, theirs.color].join(" on ")
            ? "the accent fill"
            : `${ours.color} on ${ours.background}, accent ${theirs.color} on ${theirs.background}`;
        })
        .toBe("the accent fill");
      expect(
        await page.evaluate(() => document.documentElement.dataset.accentColor),
      ).toBe(accent);

      await pill.focus();
      expect((await colours(pill)).ring).not.toBe("none");
    });
  }

  test(`the footer keeps its height when an update is found (${theme})`, async ({
    page,
  }) => {
    await open(page, "", theme);
    await expect(
      page.getByRole("button", { name: "Check for updates" }),
    ).toBeVisible();
    const without = await footer(page).boundingBox();

    await open(page, "update=1", theme);
    await expect(
      page.getByRole("button", { name: "Update available" }),
    ).toBeVisible();
    const withUpdate = await footer(page).boundingBox();

    expect(withUpdate?.height).toBe(without?.height);
    expect(withUpdate?.y).toBe(without?.y);
  });

  test(`installing the update shows its progress (${theme})`, async ({
    page,
  }) => {
    await open(page, "update=1", theme);
    await page.getByRole("button", { name: "Update available" }).click();
    await expect(
      footer(page).getByText(/Downloading\.\.\.\s+42%/),
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Update available" }),
    ).toHaveCount(0);
    expect(
      await page.evaluate(() => window.settingsPages.unhandledCommands),
    ).toEqual([]);
  });
}

test("the window is held while the update installs", async ({ page }) => {
  await open(page, "update=1", "light");
  await page.getByRole("button", { name: "Update available" }).click();
  await expect(footer(page).getByText(/Downloading\.\.\.\s+42%/)).toBeVisible();

  const held = await commands(page);
  expect(held.indexOf("hold_settings_window")).toBeGreaterThanOrEqual(0);
  expect(held.indexOf("hold_settings_window")).toBeLessThan(
    held.indexOf("plugin:updater|download_and_install"),
  );
  expect(held).not.toContain("release_settings_window");
  expect(held).not.toContain("prepare_update_install");
});

test("an update withdrawn before it installs no longer shows as available", async ({
  page,
}) => {
  await open(page, "update=1", "light");
  const pill = page.getByRole("button", { name: "Update available" });
  await expect(pill).toBeVisible();
  await page.evaluate(() => window.settingsPages.withdrawUpdate());

  await pill.click();

  await expect(pill).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Check for updates" }),
  ).toBeVisible();
  // The backend's status, which the tray shows, learns it too.
  await expect
    .poll(() =>
      page.evaluate(() =>
        window.settingsPages.calls.some(
          ({ command }) => command === "check_for_updates",
        ),
      ),
    )
    .toBe(true);
  // Nothing left to finish: the window may go again.
  await expect.poll(() => commands(page)).toContain("release_settings_window");
});

test("on Windows the settings are saved before the installer starts", async ({
  page,
}) => {
  await open(page, "platform=windows&update=1", "light");
  await page.getByRole("button", { name: "Update available" }).click();
  await expect(footer(page).getByText(/Downloading\.\.\.\s+42%/)).toBeVisible();

  const calls = await commands(page);
  expect(calls.indexOf("prepare_update_install")).toBeGreaterThanOrEqual(0);
  expect(calls.indexOf("prepare_update_install")).toBeLessThan(
    calls.indexOf("plugin:updater|download_and_install"),
  );
  expect(
    await page.evaluate(() => window.settingsPages.unhandledCommands),
  ).toEqual([]);
});

test("the Windows footer offers the update checks like the Mac one", async ({
  page,
}) => {
  await open(page, "platform=windows", "light");
  const check = page.getByRole("button", { name: "Check for updates" });
  await expect(check).toBeVisible();

  await page.evaluate(() => window.settingsPages.emitUpdateStatus("1.9.0"));
  await expect(
    page.getByRole("button", { name: "Update available" }),
  ).toBeVisible();

  await page.evaluate(() => window.settingsPages.emitUpdateStatus(null));
  await check.click();
  await expect(footer(page).getByText("Up to date")).toBeVisible();
});
