import { expect, test } from "@playwright/test";

/*
 * Settings on a WebKit older than the one Astryx is written for. macOS 10.15
 * to 13 can run Safari 14 to 16, which lack APIs that Astryx calls while it
 * loads (`Object.hasOwn`) or when a tooltip opens (the Popover API). Chromium
 * has them all, so the test takes them away before the page loads: the
 * shims in src/lib/compat.ts put back what the page needs, and without
 * `showPopover` Astryx shows its layers with `display` itself.
 *
 * The stylesheet half (no `@scope`, no `light-dark()`) exists only in a
 * build: scripts/legacy-webkit-css.test.ts covers its conversion.
 */
const OLD_WEBKIT = () => {
  const remove = (target: object, names: string[]) => {
    for (const name of names) {
      delete (target as Record<string, unknown>)[name];
    }
  };
  remove(Object, ["hasOwn"]);
  remove(Array.prototype, ["at"]);
  remove(String.prototype, ["at"]);
  remove(globalThis, ["structuredClone", "CSSScopeRule", "ToggleEvent"]);
  remove(Element.prototype, ["checkVisibility"]);
  remove(HTMLElement.prototype, [
    "popover",
    "showPopover",
    "hidePopover",
    "togglePopover",
  ]);
};

test("settings load and a tooltip opens without the APIs of a recent WebKit", async ({
  page,
}) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(OLD_WEBKIT);
  await page.goto("/tests/fixtures/settings-pages.html");

  // The shims are back; the Popover API stays missing.
  await expect(page.getByRole("navigation")).toBeVisible();
  expect(
    await page.evaluate(() => ({
      hasOwn: typeof (Object as { hasOwn?: unknown }).hasOwn,
      at: typeof [].at,
      clone: typeof structuredClone,
      visible: typeof document.body.checkVisibility,
      popover: "popover" in HTMLElement.prototype,
    })),
  ).toEqual({
    hasOwn: "function",
    at: "function",
    clone: "function",
    visible: "function",
    popover: false,
  });

  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Debug", exact: true })
    .click();
  const preview = page.getByRole("button", {
    name: "Preview sound theme",
    exact: true,
  });
  await preview.hover();
  await expect(page.getByRole("tooltip")).toHaveText("Preview sound theme");
  await expect(page.getByRole("tooltip")).toBeVisible();

  expect(errors).toEqual([]);
});

test("the legacy clone preserves data keys, sparse arrays and shared values", async ({
  page,
}) => {
  await page.addInitScript(OLD_WEBKIT);
  await page.goto("/tests/fixtures/settings-pages.html");
  await expect(page.getByRole("navigation")).toBeVisible();

  const result = await page.evaluate(() => {
    const date = new Date(0);
    const pattern = /a/i;
    const copy = structuredClone({
      data: JSON.parse('{"__proto__":{"unexpected":true}}'),
      slots: new Array(3),
      dates: [date, date],
      patterns: [pattern, pattern],
    });
    return {
      ordinary: Object.getPrototypeOf(copy.data) === Object.prototype,
      own: Object.prototype.hasOwnProperty.call(copy.data, "__proto__"),
      length: copy.slots.length,
      hole: !(0 in copy.slots),
      date: copy.dates[0] === copy.dates[1],
      pattern: copy.patterns[0] === copy.patterns[1],
    };
  });

  expect(result).toEqual({
    ordinary: true,
    own: true,
    length: 3,
    hole: true,
    date: true,
    pattern: true,
  });
});

test("the history panel swaps its shared settings theme on older WebKit", async ({
  page,
}) => {
  await page.addInitScript(OLD_WEBKIT);
  // Dev serves CSS from JavaScript. Supply the link that Rolldown writes in
  // both production pages and wait for the replacement to finish loading.
  await page.route("**/tests/fixtures/history-picker.html", async (route) => {
    const response = await route.fetch();
    const body = (await response.text()).replace(
      "</head>",
      '<link rel="stylesheet" href="/assets/main-theme-test.css"></head>',
    );
    await route.fulfill({ response, body });
  });
  await page.route("**/assets/main-theme-test.css", (route) =>
    route.fulfill({
      contentType: "text/css",
      body: ":root { --sheet: modern }",
    }),
  );
  await page.route("**/assets/legacy-webkit.css", (route) =>
    route.fulfill({
      contentType: "text/css",
      body: ":root { --sheet: legacy }",
    }),
  );
  await page.goto("/tests/fixtures/history-picker.html");
  await expect(page.getByRole("combobox")).toBeFocused();
  await expect(page.locator('link[href$="main-theme-test.css"]')).toHaveCount(
    0,
  );
  expect(
    await page.evaluate(() =>
      getComputedStyle(document.documentElement)
        .getPropertyValue("--sheet")
        .trim(),
    ),
  ).toBe("legacy");
});
