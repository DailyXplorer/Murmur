import { expect, test } from "@playwright/test";

// React writes the name and the type of an input again each time it renders
// it, so the attributes written elsewhere on the page show which rows a change
// drew again.
test("a change to one setting leaves the other rows alone", async ({
  page,
}) => {
  await page.goto("/tests/fixtures/settings-pages.html");
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Advanced", exact: true })
    .click();
  const switches = page.locator("[data-settings-scroll] [role=switch]");
  await expect(switches.nth(3)).toBeVisible();

  const { own, others } = await switches.nth(1).evaluate(async (control) => {
    const seen: MutationRecord[] = [];
    const observer = new MutationObserver((records) => seen.push(...records));
    const page = control.closest("[data-settings-scroll]");
    if (!page) throw new Error("no page");
    observer.observe(page, { attributes: true, subtree: true });
    (control as HTMLElement).click();
    // The write, its answer and the refresh that follows.
    await new Promise((resolve) => setTimeout(resolve, 500));
    observer.disconnect();
    const inputs = seen
      .map(({ target }) => target)
      .filter((target) => target instanceof HTMLInputElement);
    return {
      own: inputs.filter((input) => input === control).length,
      others: inputs.filter((input) => input !== control).length,
    };
  });
  expect(own).toBeGreaterThan(0);
  expect(others).toBe(0);
});
