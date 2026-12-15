import { expect, test, type Page } from "@playwright/test";

const open = async (page: Page, query: string, section: string) => {
  await page.goto(`/tests/fixtures/settings-pages.html?${query}`);
  await page
    .getByRole("navigation")
    .getByRole("button", { name: section, exact: true })
    .click();
};

const callsTo = (page: Page, command: string) =>
  page.evaluate(
    (name) =>
      window.settingsPages.calls
        .filter((call) => call.command === name)
        .map((call) => call.args ?? null),
    command,
  );

const expectNoUnhandledCommands = async (page: Page) =>
  expect(
    await page.evaluate(() => window.settingsPages.unhandledCommands),
  ).toEqual([]);

test.describe("how Murmur transcribes", () => {
  for (const [query, model, count] of [
    ["", "Parakeet", 25],
    ["analysis=unsupported", "Cohere Transcribe 2 Nano", 14],
    ["platform=windows", "Cohere Transcribe 2 Nano", 14],
    ["platform=windows&model=ultra", "Parakeet", 25],
  ] as const) {
    test(`the local option names the model and explains cloud fallback (${query || "Mac"})`, async ({
      page,
    }) => {
      await open(page, query, "Transcription");
      const engine = page.getByRole("radiogroup", {
        name: "How Murmur transcribes",
      });
      await expect(
        engine.getByRole("radio", { name: /On this (Mac|PC)/ }),
      ).toBeEnabled();
      await engine.getByRole("button").first().hover();
      const bubble = page.getByRole("tooltip");
      await expect(bubble).toContainText(model);
      await expect(bubble).toContainText(`${count} languages`);
      await expect(bubble).toContainText("sends your audio to ChatGPT");
      const cloud = engine.getByRole("radio", { name: /In the cloud/ });
      await expect(cloud).toBeChecked();
      // The local explanation should leave the other choice readable.
      const labelEnd = await engine
        .getByRole("button")
        .last()
        .evaluate((el) => el.getBoundingClientRect().right);
      const rect = await bubble.evaluate((el) =>
        el.getBoundingClientRect().toJSON(),
      );
      expect(rect.left).toBeGreaterThan(labelEnd);
      expect(rect.top).toBeGreaterThanOrEqual(
        await engine.evaluate((el) => el.getBoundingClientRect().top),
      );
    });
  }

  test("the choice switches the engine", async ({ page }) => {
    await open(page, "engine=cloud", "Transcription");
    const local = page.getByRole("radio", { name: /On this Mac/ });
    const cloud = page.getByRole("radio", { name: /In the cloud/ });
    await expect(cloud).toBeChecked();
    await expect(page.getByTestId("local-model-row")).toHaveCount(0);

    await local.check();
    await expect(local).toBeChecked();
    await expect(page.getByText("Ready · 505 MB")).toBeVisible();

    await cloud.check();
    await expect(cloud).toBeChecked();
    await expect(page.getByTestId("local-model-row")).toHaveCount(0);
    expect(await callsTo(page, "change_transcription_engine_setting")).toEqual([
      { engine: "local" },
      { engine: "cloud" },
    ]);
    await expectNoUnhandledCommands(page);
  });

  test("picking this Mac without the model starts its download", async ({
    page,
  }) => {
    await open(page, "engine=cloud&models=missing", "Transcription");
    await page.getByRole("radio", { name: /On this Mac/ }).check();
    await expect(page.getByText("Downloading · 42%")).toBeVisible();
    await expect(
      page.getByRole("progressbar", { name: "Downloading · 42%" }),
    ).toHaveAttribute("aria-valuenow", "42");
    expect(await callsTo(page, "change_transcription_engine_setting")).toEqual([
      { engine: "local" },
    ]);
    await expectNoUnhandledCommands(page);
  });

  test("a refused engine change says so and keeps the engine", async ({
    page,
  }) => {
    await open(page, "engine=cloud&engineRefused=1", "Transcription");
    await page.getByRole("radio", { name: /On this Mac/ }).click();
    await expect(
      page.getByText("Couldn't change how Murmur transcribes."),
    ).toBeVisible();
    await expect(
      page.getByRole("radio", { name: /In the cloud/ }),
    ).toBeChecked();
    await expectNoUnhandledCommands(page);
  });

  test("a Mac that cannot run the model keeps the cloud", async ({ page }) => {
    await open(page, "engine=cloud&analysis=os_too_old", "Transcription");
    await expect(
      page.getByRole("radio", { name: /On this Mac/ }),
    ).toBeDisabled();
    await expect(
      page.getByRole("button", {
        name: "Local transcription needs macOS 15 or later.",
      }),
    ).toBeVisible();
    await expectNoUnhandledCommands(page);
  });

  const meetings = "Also used by Meetings.";
  for (const [query, lines, buttons, info] of [
    ["models=missing", ["Not downloaded"], ["Download (505 MB)"], meetings],
    ["models=downloading", ["Downloading · 42%"], ["Cancel"], meetings],
    ["models=preparing", ["Preparing…"], [], "Takes about 15 seconds."],
    ["models=ready", ["Ready · 505 MB"], ["Delete"], meetings],
    [
      "models=optimizing",
      ["Optimizing the speech model for this macOS version…"],
      [],
      null,
    ],
    [
      "models=failed",
      ["Download stopped", "No internet connection."],
      ["Try again"],
      null,
    ],
    [
      "models=serverDown",
      ["Download stopped", "The server isn't responding."],
      ["Try again"],
      null,
    ],
    [
      "models=damaged",
      ["Download stopped", "The file arrived damaged."],
      ["Try again"],
      null,
    ],
    [
      "models=noSpace",
      ["Not enough space", "556 MB needed, 120 MB free."],
      ["Try again"],
      null,
    ],
    [
      "models=disk",
      ["Download stopped", "Couldn't save it on this Mac."],
      ["Try again"],
      null,
    ],
    [
      "models=prepareFailed",
      ["Couldn't load", "Downloaded but won't start."],
      ["Try again", "Delete"],
      null,
    ],
    ["analysis=unsupported", ["Ready · 740 MB"], ["Delete"], null],
    ["analysis=os_too_old", ["Not available"], [], "Needs macOS 15 or later."],
  ] as const) {
    test(`the model row when ${query}`, async ({ page }) => {
      await open(page, `engine=local&${query}`, "Transcription");
      const row = page.getByTestId("local-model-row");
      await expect(row.locator("p")).toHaveText([...lines]);
      await expect(
        row.getByRole("button", { name: info ?? "no info bubble" }),
      ).toHaveCount(info === null ? 0 : 1);
      await expect(
        row.getByRole("button", {
          name: /^(Download|Cancel|Try again|Delete)/,
        }),
      ).toHaveText([...buttons]);
      await expectNoUnhandledCommands(page);
    });
  }

  test("the model row's buttons call their commands", async ({ page }) => {
    await open(page, "engine=local&models=failed", "Transcription");
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.getByRole("button", { name: "Cancel" })).toBeVisible();
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByText("Not downloaded")).toBeVisible();
    expect(await callsTo(page, "download_local_model")).toHaveLength(1);
    expect(await callsTo(page, "cancel_local_model_download")).toHaveLength(1);
    await expectNoUnhandledCommands(page);
  });

  for (const [query, expected, absent] of [
    [
      "",
      [
        "Dictation will use the cloud until you download it again.",
        "Meetings will show one speaker per audio source.",
      ],
      "You won't be able to dictate",
    ],
    [
      "&account=none",
      [
        "You won't be able to dictate until you download it again or connect ChatGPT.",
        "Meetings will show one speaker per audio source.",
      ],
      "Dictation will use the cloud",
    ],
    [
      "&analysis=unsupported",
      ["Dictation will use the cloud until you download it again."],
      "Meetings will show one speaker",
    ],
  ] as const) {
    test(`delete asks first (${query || "with an account"})`, async ({
      page,
    }) => {
      await open(page, `engine=local${query}`, "Transcription");
      await page.getByRole("button", { name: "Delete" }).click();
      const dialog = page.getByRole("dialog", {
        name: "Delete the local model?",
      });
      for (const text of expected) {
        await expect(dialog.getByText(text)).toBeVisible();
      }
      await expect(dialog.getByText(absent, { exact: false })).toHaveCount(0);
      expect(await callsTo(page, "delete_local_model")).toHaveLength(0);

      await dialog.getByRole("button", { name: "Delete model" }).click();
      await expect(dialog).toHaveCount(0);
      await expect(page.getByText("Not downloaded")).toBeVisible();
      expect(await callsTo(page, "delete_local_model")).toHaveLength(1);
      await expectNoUnhandledCommands(page);
    });
  }

  for (const [models, primary] of [
    ["prepareFailed", "Try again"],
    ["cancelled", "Download (505 MB)"],
  ] as const) {
    test(`what a stopped download left can be deleted (${models})`, async ({
      page,
    }) => {
      await open(page, `engine=local&models=${models}`, "Transcription");
      const row = page.getByTestId("local-model-row");
      const actions = row.getByRole("button", {
        name: /^(Download|Cancel|Try again|Delete)/,
      });
      await expect(actions).toHaveText([primary, "Delete"]);

      await row.getByRole("button", { name: "Delete" }).click();
      const dialog = page.getByRole("dialog", {
        name: "Delete the local model?",
      });
      await expect(dialog).toBeVisible();
      expect(await callsTo(page, "delete_local_model")).toHaveLength(0);

      await dialog.getByRole("button", { name: "Delete model" }).click();
      await expect(row.getByText("Not downloaded")).toBeVisible();
      await expect(actions).toHaveText(["Download (505 MB)"]);
      expect(await callsTo(page, "delete_local_model")).toHaveLength(1);
      await expectNoUnhandledCommands(page);
    });
  }

  test("without ChatGPT, local mode offers it and AI cleanup waits for it", async ({
    page,
  }) => {
    await open(page, "engine=local&account=none", "Transcription");
    await expect(
      page.getByRole("button", {
        name: "Connect your ChatGPT account for AI cleanup, more languages and cloud transcription.",
      }),
    ).toBeVisible();
    await expect(
      page.getByRole("switch", { name: "Cleanup and formatting" }),
    ).toBeDisabled();
    await expect(
      page.getByRole("button", {
        name: /^Connect ChatGPT to use AI cleanup\./,
      }),
    ).toBeVisible();
    await expect(
      page.getByText("Connect ChatGPT to use AI cleanup."),
    ).toHaveCount(0);
    await expectNoUnhandledCommands(page);
  });

  test("with ChatGPT, AI cleanup stays available", async ({ page }) => {
    await open(page, "engine=local", "Transcription");
    await expect(
      page.getByRole("switch", { name: "Cleanup and formatting" }),
    ).toBeEnabled();
    await expect(
      page.getByRole("button", {
        name: /^Connect ChatGPT to use AI cleanup\./,
      }),
    ).toHaveCount(0);
  });
});

test.describe("the model's Delete in Meetings", () => {
  const speakerGroup = (page: Page) =>
    page.locator("section").filter({
      has: page.getByRole("heading", {
        name: "Speaker detection",
        exact: true,
      }),
    });
  const actions = (page: Page) =>
    speakerGroup(page).getByRole("button", {
      name: /^(Download|Retry|Cancel|Delete)/,
    });

  for (const [query, consequence] of [
    ["", "Dictation will use the cloud until you download it again."],
    [
      "&account=none",
      "You won't be able to dictate until you download it again or connect ChatGPT.",
    ],
  ] as const) {
    test(`asks first while dictation runs on this Mac (${query || "with an account"})`, async ({
      page,
    }) => {
      await open(page, `engine=local${query}`, "Meetings");
      const remove = speakerGroup(page).getByRole("button", {
        name: "Delete models",
      });
      await remove.click();
      const dialog = page.getByRole("dialog", {
        name: "Delete the local model?",
      });
      await expect(dialog.getByText(consequence)).toBeVisible();
      await expect(
        dialog.getByText("Meetings will show one speaker per audio source."),
      ).toBeVisible();
      expect(await callsTo(page, "delete_local_model")).toHaveLength(0);

      await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
      await expect(dialog).toHaveCount(0);
      await expect(remove).toBeVisible();
      expect(await callsTo(page, "delete_local_model")).toHaveLength(0);

      await remove.click();
      await dialog.getByRole("button", { name: "Delete model" }).click();
      await expect(actions(page)).toHaveText(["Download"]);
      expect(await callsTo(page, "delete_local_model")).toHaveLength(1);
      await expectNoUnhandledCommands(page);
    });
  }

  test("what a stopped download left can be deleted there too", async ({
    page,
  }) => {
    await open(page, "models=prepareFailed", "Meetings");
    await expect(actions(page)).toHaveText(["Retry", "Delete models"]);
    await speakerGroup(page)
      .getByRole("button", { name: "Delete models" })
      .click();
    await expect(actions(page)).toHaveText(["Download"]);
    expect(await callsTo(page, "delete_local_model")).toHaveLength(1);
    await expectNoUnhandledCommands(page);
  });
});

test.describe("the one-time local transcription card", () => {
  const card = (page: Page) =>
    page.getByRole("region", { name: "New: local transcription, no quota." });

  test("the card reports the active language count on Intel Macs", async ({
    page,
  }) => {
    await open(page, "card=1&models=ready&analysis=unsupported", "General");
    await expect(card(page)).toContainText("14 languages");
    await open(
      page,
      "card=1&models=ready&analysis=unsupported&lang=es",
      "General",
    );
    await expect(page.getByText(/14 idiomas/)).toBeVisible();
    await expect(page.getByText(/idiomas europeos/)).toHaveCount(0);
    await open(
      page,
      "card=1&models=ready&analysis=unsupported&model=ultra",
      "General",
    );
    await expect(card(page)).toContainText("25 languages");
  });

  test("Download switches to this Mac once the model is ready", async ({
    page,
  }) => {
    await open(page, "card=1&models=missing", "General");
    await card(page).getByRole("button", { name: "Download (505 MB)" }).click();
    await expect(card(page).getByText(/Downloading… 42%/)).toBeVisible();
    expect(await callsTo(page, "switch_to_local_when_ready")).toHaveLength(1);

    await page.evaluate(() => window.settingsPages.finishModelDownload());
    await expect(page.getByText("Now transcribing on this Mac.")).toBeVisible();
    await expect(card(page)).toHaveCount(0);

    await page
      .getByRole("navigation")
      .getByRole("button", { name: "Transcription", exact: true })
      .click();
    await expect(
      page.getByRole("radio", { name: /On this Mac/ }),
    ).toBeChecked();
    await expectNoUnhandledCommands(page);
  });

  test("a model already on this Mac switches at once", async ({ page }) => {
    await open(page, "card=1&models=ready", "Transcription");
    await card(page)
      .getByRole("button", { name: "Use local transcription" })
      .click();
    await expect(page.getByText("Now transcribing on this Mac.")).toBeVisible();
    await expect(card(page)).toHaveCount(0);
    await expect(
      page.getByRole("radio", { name: /On this Mac/ }),
    ).toBeChecked();
    await expectNoUnhandledCommands(page);
  });

  test("closing it saves that it was closed", async ({ page }) => {
    await open(page, "card=1", "General");
    await card(page).getByRole("button", { name: "Dismiss" }).click();
    await expect(card(page)).toHaveCount(0);
    expect(
      await callsTo(page, "change_local_stt_card_dismissed_setting"),
    ).toEqual([{ dismissed: true }]);
    await page
      .getByRole("navigation")
      .getByRole("button", { name: "Transcription", exact: true })
      .click();
    await expect(card(page)).toHaveCount(0);
    await expectNoUnhandledCommands(page);
  });

  for (const [query, section] of [
    ["card=1&engine=local", "General"],
    ["card=1&analysis=os_too_old", "General"],
    ["card=1", "History"],
    ["", "General"],
  ] as const) {
    test(`it stays hidden (${query || "dismissed"}, ${section})`, async ({
      page,
    }) => {
      await open(page, query, section);
      await expect(page.getByRole("main", { name: section })).toBeVisible();
      await expect
        .poll(() => callsTo(page, "get_local_model_status"))
        .not.toHaveLength(0);
      await page.waitForTimeout(300);
      await expect(card(page)).toHaveCount(0);
      await expectNoUnhandledCommands(page);
    });
  }

  const cardDownloadThen = async (page: Page, undo: () => Promise<void>) => {
    await open(page, "card=1&models=missing", "General");
    await card(page).getByRole("button", { name: "Download (505 MB)" }).click();
    await expect(card(page).getByText(/Downloading… 42%/)).toBeVisible();
    await undo();
    await page
      .getByRole("navigation")
      .getByRole("button", { name: "General", exact: true })
      .click();
    await expect(card(page)).toBeVisible();
    await expect(card(page).getByText(/Murmur switches/)).toHaveCount(0);
  };

  test("a download Meetings starts after a cancel switches nothing", async ({
    page,
  }) => {
    await cardDownloadThen(page, async () => {
      await page
        .getByRole("navigation")
        .getByRole("button", { name: "Meetings", exact: true })
        .click();
      await page.getByRole("button", { name: "Cancel", exact: true }).click();
      await page.getByRole("button", { name: "Download", exact: true }).click();
      await expect(
        page.getByRole("button", { name: "Cancel", exact: true }),
      ).toBeVisible();
    });
    await expect(
      card(page).getByRole("button", { name: "Use local transcription" }),
    ).toBeVisible();
    await expectNoUnhandledCommands(page);
  });

  test("choosing the cloud by hand drops the pending switch", async ({
    page,
  }) => {
    await cardDownloadThen(page, async () => {
      await page
        .getByRole("navigation")
        .getByRole("button", { name: "Transcription", exact: true })
        .click();
      await page.getByRole("radio", { name: /On this Mac/ }).check();
      await page.getByRole("radio", { name: /In the cloud/ }).check();
      await expect(
        page.getByRole("radio", { name: /In the cloud/ }),
      ).toBeChecked();
    });
    await expect(
      card(page).getByRole("button", { name: "Use local transcription" }),
    ).toBeVisible();
    await expectNoUnhandledCommands(page);
  });

  test("it shows on General and Transcription", async ({ page }) => {
    for (const section of ["General", "Transcription"]) {
      await open(page, "card=1", section);
      await expect(card(page)).toBeVisible();
    }
  });
});

test.describe("lines about the engine used", () => {
  test("History marks only the fallbacks", async ({ page }) => {
    await open(page, "history=fallback", "History");
    for (const text of [
      "Transcribed in the cloud: the local model wasn't ready.",
      "Transcribed in the cloud: local transcription failed.",
      "Transcribed in the cloud: this language isn't supported on this Mac.",
      "Transcribed on this Mac: the ChatGPT limit was reached.",
      "Transcribed on this Mac: ChatGPT was unavailable.",
    ]) {
      await expect(page.getByText(text)).toHaveCount(1);
    }
    await expect(
      page.getByText(/^Transcribed (in the cloud|on this Mac):/),
    ).toHaveCount(5);
    await expectNoUnhandledCommands(page);
  });

  test("History shows no line for the chosen engine", async ({ page }) => {
    await open(page, "", "History");
    await expect(
      page.getByText("The quarterly report is ready for review."),
    ).toBeVisible();
    await expect(
      page.getByText(/^Transcribed (in the cloud|on this Mac):/),
    ).toHaveCount(0);
  });

  for (const [query, count] of [
    ["&localFallback=1", 1],
    ["", 0],
  ] as const) {
    test(`a meeting says when this Mac filled in (${count})`, async ({
      page,
    }) => {
      await open(page, `meetings=1${query}`, "Meetings");
      await page.getByRole("button", { name: /Point hebdo produit/ }).click();
      await expect(page.getByRole("tab", { name: "Summary" })).toBeVisible();
      await expect(
        page.getByText(
          "Codex was unavailable for 12 minutes of this meeting, so that part was transcribed on this Mac.",
        ),
      ).toHaveCount(count);
      await expectNoUnhandledCommands(page);
    });
  }

  test("About credits Moondream and NVIDIA in the licences dialog only", async ({
    page,
  }) => {
    await open(page, "", "About");
    await expect(page.getByText("View licences")).toBeVisible();
    await expect(page.getByText(/Parakeet/)).toHaveCount(0);
    await page.getByRole("button", { name: "View licences" }).click();
    const dialog = page.getByRole("dialog", { name: "Model licences" });
    await expect(
      dialog.getByText(
        /Parakeet Ultra by Moondream, from Parakeet TDT 0\.6B v3 by NVIDIA/,
      ),
    ).toBeVisible();
    await expect(dialog.getByText(/CC BY 4\.0/).first()).toBeVisible();
    await expect(dialog.getByText(/handy-computer/)).toBeVisible();
    await expectNoUnhandledCommands(page);
  });
});
