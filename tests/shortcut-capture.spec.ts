import { expect, test, type Page } from "@playwright/test";

// Every Astryx Button carries an empty live region of its own, for its
// loading state; the status meant here is the one outside the buttons.
const OWN_STATUS = '[role="status"]:not(.astryx-button [role="status"])';

const field = (page: Page, id: string) =>
  page
    .getByTestId(`shortcut-${id}`)
    .getByRole("button", { name: /: Press keys\.\.\.$/ });

const capture = (page: Page, id: string) =>
  page.getByTestId(`shortcut-${id}`).locator(OWN_STATUS);

const calls = (page: Page) =>
  page.evaluate(() => window.shortcutCapture.calls());

test.beforeEach(async ({ page }) => {
  await page.goto("/tests/fixtures/shortcut-capture.html");
  await expect(field(page, "transcribe")).toHaveText("Option + Space");
});

test("opening a second shortcut field moves the capture to it", async ({
  page,
}) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await field(page, "cancel").click();
  await expect(capture(page, "cancel")).toBeVisible();
  await expect(capture(page, "transcribe")).toHaveCount(0);

  await page.keyboard.press("F8");

  await expect(field(page, "cancel")).toHaveText("F8");
  await expect(field(page, "transcribe")).toHaveText("Option + Space");
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding cancel f8",
      "resume_all_bindings",
    ]);
});

const leaveWindow: Record<string, () => void> = {
  "switching to another app": () => {
    window.dispatchEvent(new Event("blur"));
  },
  "hiding the Settings window": () => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  },
  "leaving the settings page": () => {
    window.shortcutCapture.unmount();
  },
};

for (const [action, leave] of Object.entries(leaveWindow)) {
  test(`${action} while capturing turns the shortcuts back on`, async ({
    page,
  }) => {
    await field(page, "transcribe").click();
    await expect(capture(page, "transcribe")).toBeVisible();
    await expect.poll(() => calls(page)).toEqual(["suspend_all_bindings"]);

    await page.evaluate(leave);

    await expect(capture(page, "transcribe")).toHaveCount(0);
    await expect
      .poll(() => calls(page))
      .toEqual(["suspend_all_bindings", "resume_all_bindings"]);
  });
}

test("a Command shortcut is saved even though macOS drops the letter's key-up", async ({
  page,
}) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  await page.keyboard.down("Meta");
  await page.keyboard.down("Shift");
  await expect(capture(page, "transcribe")).toHaveText("Shift + Command");
  await page.keyboard.down("d");
  await page.keyboard.up("Shift");
  await page.keyboard.up("Meta");

  await expect(field(page, "transcribe")).toHaveText("Shift + Command + D");
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding transcribe shift+command+d",
      "resume_all_bindings",
    ]);
});

test("the first main key ends the capture", async ({ page }) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  await page.keyboard.down("F5");
  await page.keyboard.down("F6");
  await page.keyboard.up("F6");
  await page.keyboard.up("F5");

  await expect(field(page, "transcribe")).toHaveText("F5");
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding transcribe f5",
      "resume_all_bindings",
    ]);
});

test("keys are sent in the spelling the shortcut parser accepts", async ({
  page,
}) => {
  await field(page, "cancel").click();
  await page.keyboard.press("PageUp");
  await expect(field(page, "cancel")).toHaveText("Page Up");

  await field(page, "cancel").click();
  await page.keyboard.press("NumpadAdd");
  await expect(field(page, "cancel")).toHaveText("Numpad +");

  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding cancel pageup",
      "resume_all_bindings",
      "suspend_all_bindings",
      "change_binding cancel numpadadd",
      "resume_all_bindings",
    ]);
});

test("a shortcut shows the keys the keyboard layout prints", async ({
  page,
}) => {
  // On AZERTY the default meeting shortcut is on the "," key.
  await expect(field(page, "meeting_toggle")).toHaveText(
    "Ctrl + Option + Command + ,",
  );
  await expect(field(page, "paste_last")).toHaveText("Ctrl + Command + V");

  // The key printed M is the one a US keyboard calls ";".
  await field(page, "meeting_toggle").click();
  await expect(capture(page, "meeting_toggle")).toBeVisible();
  await page.keyboard.press("Control+Alt+Meta+Semicolon");

  await expect(field(page, "meeting_toggle")).toHaveText(
    "Ctrl + Option + Command + M",
  );
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding meeting_toggle ctrl+option+command+;",
      "resume_all_bindings",
    ]);
});

test("a bare Escape abandons the edit instead of binding Escape", async ({
  page,
}) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  await page.keyboard.press("Escape");

  await expect(field(page, "transcribe")).toHaveText("Option + Space");
  await expect
    .poll(() => calls(page))
    .toEqual(["suspend_all_bindings", "resume_all_bindings"]);
});

test("side buttons and middle click record as mouse shortcuts with readable labels", async ({
  page,
}) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 3,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(field(page, "transcribe")).toHaveText("Mouse 4");

  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 4,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(field(page, "transcribe")).toHaveText("Mouse 5");

  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 1,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(field(page, "transcribe")).toHaveText("Middle click");

  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding transcribe mouse4",
      "resume_all_bindings",
      "suspend_all_bindings",
      "change_binding transcribe mouse5",
      "resume_all_bindings",
      "suspend_all_bindings",
      "change_binding transcribe mouse3",
      "resume_all_bindings",
    ]);
});

test("mouse buttons combine with held modifiers", async ({ page }) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 3,
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
      }),
    );
  });

  await expect(field(page, "transcribe")).toHaveText("Ctrl + Mouse 4");
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding transcribe ctrl+mouse4",
      "resume_all_bindings",
    ]);
});

test("left and right clicks never record as a shortcut", async ({ page }) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  // Left click inside the capture field does not record it.
  await capture(page, "transcribe").click({ button: "left" });
  await expect(capture(page, "transcribe")).toBeVisible();

  // Right click does not record it either.
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 2,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(capture(page, "transcribe")).toBeVisible();
  await expect.poll(() => calls(page)).toEqual(["suspend_all_bindings"]);
});

test("native mouse capture events commit the shortcut on macOS", async ({
  page,
}) => {
  await field(page, "transcribe").click();
  await expect(capture(page, "transcribe")).toBeVisible();

  await page.evaluate(() =>
    window.shortcutCapture.emitMouseCapture("option+mouse4"),
  );

  await expect(field(page, "transcribe")).toHaveText("Option + Mouse 4");
  await expect
    .poll(() => calls(page))
    .toEqual([
      "suspend_all_bindings",
      "change_binding transcribe option+mouse4",
      "resume_all_bindings",
    ]);
});

test("mouse button names follow the app language", async ({ page }) => {
  await page.goto("/tests/fixtures/shortcut-capture.html?lang=fr");
  const transcribeButton = page
    .getByTestId("shortcut-transcribe")
    .locator('[data-control="field"]');
  await expect(transcribeButton).toHaveText("Option + Espace");

  await transcribeButton.click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 3,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(transcribeButton).toHaveText("Souris 4");

  await transcribeButton.click();
  await expect(capture(page, "transcribe")).toBeVisible();
  await page.evaluate(() => {
    window.dispatchEvent(
      new MouseEvent("mousedown", {
        button: 1,
        bubbles: true,
        cancelable: true,
      }),
    );
  });
  await expect(transcribeButton).toHaveText("Clic central");
});

test("a refused shortcut leaves an action that had none without one", async ({
  page,
}) => {
  await page.goto("/tests/fixtures/shortcut-capture.html?refused=f8");
  await expect(field(page, "meeting_paste_new")).toHaveText("Not set");

  await field(page, "meeting_paste_new").click();
  await expect(capture(page, "meeting_paste_new")).toBeVisible();
  await page.keyboard.press("F8");

  await expect(page.getByText(/is already used by/)).toBeVisible();
  await expect(field(page, "meeting_paste_new")).toHaveText("Not set");
});

test("a refused reset says why", async ({ page }) => {
  await page.goto(
    "/tests/fixtures/shortcut-capture.html?refused=option%2Bspace",
  );

  await page
    .getByTestId("shortcut-transcribe")
    .getByRole("button", { name: /^Reset/ })
    .click();

  await expect.poll(() => calls(page)).toEqual(["reset_binding transcribe"]);
  await expect(page.getByText(/is already used by/)).toBeVisible();
});
