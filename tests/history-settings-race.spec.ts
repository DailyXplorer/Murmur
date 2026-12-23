import { expect, test, type Page } from "@playwright/test";

interface HistoryEntry {
  id: number;
  transcription_text: string;
}

const historyEntry = ({ id, transcription_text }: HistoryEntry) => ({
  file_name: `history-${id}.wav`,
  id,
  saved: false,
  timestamp: 1_700_000_000 + id,
  title: `History ${id}`,
  transcription_text,
  raw_text: null,
  cleanup: null,
  engine: "cloud" as const,
  fallback_reason: null,
  version_count: 0,
});

const openRaceFixture = async (page: Page) => {
  await page.goto("/tests/fixtures/history-settings-race.html");
  await page.waitForFunction(() => window.historyRace?.ready === true);
};

test("keeps an added entry that arrives before a stale first page", async ({
  page,
}) => {
  await openRaceFixture(page);

  const liveEntry = historyEntry({ id: 101, transcription_text: "Live entry" });
  const olderEntry = historyEntry({ id: 1, transcription_text: "Older entry" });
  const settledCommitBeforeResponse = await page.evaluate(() =>
    window.historyRace.settledCommitCount(),
  );

  await page.evaluate(
    (entry) => window.historyRace.emit({ action: "added", entry }),
    liveEntry,
  );
  await page.evaluate(
    (entry) => window.historyRace.resolveFirstPage([entry]),
    olderEntry,
  );
  await page.waitForFunction(
    (previousCommit) =>
      window.historyRace.inFlightHistoryRequests() === 0 &&
      window.historyRace.settledCommitCount() > previousCommit,
    settledCommitBeforeResponse,
  );

  await expect(page.getByText("Live entry", { exact: true })).toBeVisible();
  await expect(page.getByText("Older entry", { exact: true })).toBeVisible();
});

test("deduplicates an added entry already returned by the first page", async ({
  page,
}) => {
  await openRaceFixture(page);

  const sharedEntry = historyEntry({
    id: 202,
    transcription_text: "Shared entry",
  });

  await page.evaluate(
    (entry) => window.historyRace.resolveFirstPage([entry]),
    sharedEntry,
  );
  await expect(page.getByText("Shared entry", { exact: true })).toBeVisible();
  await page.evaluate(
    (entry) => window.historyRace.emit({ action: "added", entry }),
    sharedEntry,
  );

  await expect(page.getByText("Shared entry", { exact: true })).toHaveCount(1);
});

test("keeps an update that arrives while the first page is in flight", async ({
  page,
}) => {
  await openRaceFixture(page);

  const staleEntry = historyEntry({
    id: 303,
    transcription_text: "Stale transcription",
  });
  const updatedEntry = historyEntry({
    id: 303,
    transcription_text: "Updated transcription",
  });

  await page.evaluate(
    (entry) => window.historyRace.emit({ action: "updated", entry }),
    updatedEntry,
  );
  await page.evaluate(
    (entry) => window.historyRace.resolveFirstPage([entry]),
    staleEntry,
  );

  await expect(
    page.getByText("Updated transcription", { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText("Stale transcription", { exact: true }),
  ).toHaveCount(0);
});

// A search finds old dictations: transcribing one again must not put it above
// the newest ones.
for (const when of ["after", "during"] as const) {
  test(`keeps an update to an entry further down out of the list ${when} a page request`, async ({
    page,
  }) => {
    await openRaceFixture(page);
    const shown = historyEntry({ id: 900, transcription_text: "Newest" });
    const older = historyEntry({ id: 5, transcription_text: "Much older" });
    const load = () =>
      page.evaluate(
        (entry) => window.historyRace.resolveFirstPage([entry]),
        shown,
      );

    if (when === "after") {
      await load();
      await expect(page.getByText("Newest", { exact: true })).toBeVisible();
    }
    await page.evaluate(
      (entry) => window.historyRace.emit({ action: "updated", entry }),
      older,
    );
    if (when === "during") await load();

    await expect(page.getByText("Newest", { exact: true })).toBeVisible();
    await expect(page.getByText("Much older", { exact: true })).toHaveCount(0);
  });
}

test("keeps an entry added then updated while the first page is in flight", async ({
  page,
}) => {
  await openRaceFixture(page);

  await page.evaluate(
    async ([added, updated]) => {
      await window.historyRace.emit({ action: "added", entry: added });
      await window.historyRace.emit({ action: "updated", entry: updated });
    },
    [
      historyEntry({ id: 901, transcription_text: "First text" }),
      historyEntry({ id: 901, transcription_text: "Second text" }),
    ],
  );
  await page.evaluate(
    (entry) => window.historyRace.resolveFirstPage([entry]),
    historyEntry({ id: 900, transcription_text: "Newest" }),
  );

  await expect(page.getByText("Newest", { exact: true })).toBeVisible();
  await expect(page.getByText("Second text", { exact: true })).toBeVisible();
});

test("removes an entry the backend deleted", async ({ page }) => {
  await openRaceFixture(page);

  const expiredEntry = historyEntry({ id: 404, transcription_text: "Expired" });
  const keptEntry = historyEntry({ id: 405, transcription_text: "Kept" });
  await page.evaluate(
    (entries) => window.historyRace.resolveFirstPage(entries),
    [keptEntry, expiredEntry],
  );
  await expect(page.getByText("Expired", { exact: true })).toBeVisible();

  await page.evaluate(() =>
    window.historyRace.emit({ action: "deleted", id: 404 }),
  );

  await expect(page.getByText("Expired", { exact: true })).toHaveCount(0);
  await expect(page.getByText("Kept", { exact: true })).toBeVisible();
});

test("drops entries deleted while the first page is in flight", async ({
  page,
}) => {
  await openRaceFixture(page);

  const staleEntry = historyEntry({ id: 808, transcription_text: "Stale row" });
  const addedEntry = historyEntry({ id: 809, transcription_text: "Added row" });
  const keptEntry = historyEntry({ id: 807, transcription_text: "Kept row" });
  await page.evaluate(
    (entry) => window.historyRace.emit({ action: "added", entry }),
    addedEntry,
  );
  await page.evaluate(async () => {
    await window.historyRace.emit({ action: "deleted", id: 808 });
    await window.historyRace.emit({ action: "deleted", id: 809 });
  });
  await page.evaluate(
    (entries) => window.historyRace.resolveFirstPage(entries),
    [staleEntry, keptEntry],
  );
  await page.waitForFunction(
    () => window.historyRace.inFlightHistoryRequests() === 0,
  );

  await expect(page.getByText("Kept row", { exact: true })).toBeVisible();
  await expect(page.getByText("Stale row", { exact: true })).toHaveCount(0);
  await expect(page.getByText("Added row", { exact: true })).toHaveCount(0);
});

test("keeps starred rows when the history is cleared and reads the page again", async ({
  page,
}) => {
  await openRaceFixture(page);

  await page.evaluate(
    (entries) => window.historyRace.resolveFirstPage(entries),
    [
      { ...historyEntry({ id: 1, transcription_text: "One" }), saved: true },
      historyEntry({ id: 2, transcription_text: "Two" }),
    ],
  );
  await expect(page.getByText("Two", { exact: true })).toBeVisible();

  await page.evaluate(() => window.historyRace.emit({ action: "cleared" }));

  // The first page is read again; the list shows "Loading" until it answers.
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 2,
  );
  await expect(page.getByText("Two", { exact: true })).toHaveCount(0);
  await page.evaluate(() =>
    window.historyRace.resolveHistoryRequest(
      1,
      [
        {
          file_name: "history-1.wav",
          id: 1,
          saved: true,
          timestamp: 1_700_000_001,
          title: "History 1",
          transcription_text: "One",
          raw_text: null,
          cleanup: null,
          engine: "cloud",
          fallback_reason: null,
          version_count: 0,
        },
      ],
      false,
    ),
  );
  await expect(page.getByText("One", { exact: true })).toBeVisible();
  await expect(page.getByText("Two", { exact: true })).toHaveCount(0);
});

test("shows the empty history when nothing was starred before the clear", async ({
  page,
}) => {
  await openRaceFixture(page);

  await page.evaluate(
    (entries) => window.historyRace.resolveFirstPage(entries),
    [historyEntry({ id: 2, transcription_text: "Two" })],
  );
  await expect(page.getByText("Two", { exact: true })).toBeVisible();

  await page.evaluate(() => window.historyRace.emit({ action: "cleared" }));
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 2,
  );
  await page.evaluate(() =>
    window.historyRace.resolveHistoryRequest(1, [], false),
  );

  await expect(page.getByText("Two", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/No transcriptions yet/)).toBeVisible();
});

test("reads the history again when it is cleared during a page request", async ({
  page,
}) => {
  await openRaceFixture(page);

  await page.evaluate(() => window.historyRace.emit({ action: "cleared" }));
  // The page request was answered from before the clear.
  await page.evaluate(
    (entries) => window.historyRace.resolveFirstPage(entries),
    [historyEntry({ id: 1, transcription_text: "Before the clear" })],
  );
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 2,
  );
  await page.evaluate(() =>
    window.historyRace.resolveHistoryRequest(1, [], false),
  );

  await expect(page.getByText("Before the clear", { exact: true })).toHaveCount(
    0,
  );
  await expect(page.getByText(/No transcriptions yet/)).toBeVisible();
});

test("handles an unlisten rejection during cleanup", async ({ page }) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=unlisten-reject",
  );
  await page.waitForFunction(() => window.historyRace?.ready === true);

  await page.evaluate(() => window.historyRace.unmount());
  await page.waitForFunction(() => window.historyRace.unlistenAttempts() === 1);
  const unhandledRejections = await page.evaluate(async () => {
    await Promise.resolve();
    await Promise.resolve();
    return window.historyRace.unhandledRejections();
  });

  expect(unhandledRejections).toBe(0);
});

test("loads history after listener registration rejects", async ({ page }) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=listen-reject",
  );
  await page.waitForFunction(
    () => window.historyRace.listenRequestCount() === 1,
  );
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 1,
  );

  const fallbackEntry = historyEntry({
    id: 707,
    transcription_text: "History after listener registration rejection",
  });
  await page.evaluate((entry) => {
    window.historyRace.resolveHistoryRequest(0, [entry], false);
  }, fallbackEntry);

  await expect(
    page.getByText("History after listener registration rejection", {
      exact: true,
    }),
  ).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => window.historyRace.inFlightHistoryRequests()),
    )
    .toBe(0);
  await expect
    .poll(() => page.evaluate(() => window.historyRace.unhandledRejections()))
    .toBe(0);
});

test("queues a first-page refresh after a delete rollback during pagination", async ({
  page,
}) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delete-refresh",
  );
  await page.waitForFunction(() => window.historyRace?.ready === true);

  const restoredEntry = historyEntry({
    id: 505,
    transcription_text: "Restored after delete failure",
  });
  await page.evaluate((entry) => {
    window.historyRace.resolveHistoryRequest(0, [entry], true);
  }, restoredEntry);
  await expect(
    page.getByText("Restored after delete failure", { exact: true }),
  ).toBeVisible();
  await page.waitForFunction(
    () => window.historyRace.inFlightHistoryRequests() === 0,
  );

  await page.getByRole("button", { name: "Show more" }).click();
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 2,
  );
  await page.evaluate(() => window.historyRace.failNextDelete());
  await page.getByRole("button", { name: "Delete entry" }).click();

  await page.evaluate(() =>
    window.historyRace.resolveHistoryRequest(1, [], false),
  );
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 3,
  );
  await expect(
    page.getByText("Failed to delete entry. Please try again."),
  ).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => window.historyRace.historyRequestCursors()))
    .toEqual([null, 505, null]);
  await expect
    .poll(() =>
      page.evaluate(() => window.historyRace.maxInFlightHistoryRequests()),
    )
    .toBe(1);

  await page.evaluate((entry) => {
    window.historyRace.resolveHistoryRequest(2, [entry], false);
  }, restoredEntry);
  await expect(
    page.getByText("Restored after delete failure", { exact: true }),
  ).toBeVisible();
});

test("waits for the history listener before capturing the first page", async ({
  page,
}) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delayed-listen",
  );
  await page.waitForFunction(
    () => window.historyRace.listenRequestCount() === 1,
  );

  const liveEntry = historyEntry({
    id: 606,
    transcription_text: "Persisted before listener registration",
  });
  await page.evaluate(
    (entry) =>
      window.historyRace.emitBeforeListener({ action: "added", entry }),
    liveEntry,
  );
  await page.evaluate(() => window.historyRace.resolveListener());
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 1,
  );
  await page.evaluate(() =>
    window.historyRace.resolveCapturedHistoryRequest(0),
  );

  await expect(
    page.getByText("Persisted before listener registration", { exact: true }),
  ).toBeVisible();
});

test("cleans up a listener that registers after the component unmounts", async ({
  page,
}) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delayed-listen",
  );
  await page.waitForFunction(
    () => window.historyRace.listenRequestCount() === 1,
  );

  await page.evaluate(() => window.historyRace.unmount());
  await page.evaluate(() => window.historyRace.resolveListener());
  await page.waitForFunction(() => window.historyRace.unlistenAttempts() === 1);
  await expect
    .poll(() => page.evaluate(() => window.historyRace.unhandledRejections()))
    .toBe(0);
});

test("older dictations load on a click, so the settings below stay in reach", async ({
  page,
}) => {
  await page.setViewportSize({ width: 780, height: 600 });
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delete-refresh",
  );
  await page.waitForFunction(() => window.historyRace?.ready === true);
  const page1 = Array.from({ length: 30 }, (_, index) =>
    historyEntry({
      id: 100 - index,
      transcription_text: `Dictation ${100 - index}`,
    }),
  );
  await page.evaluate(
    (rows) => window.historyRace.resolveHistoryRequest(0, rows, true),
    page1,
  );
  await expect(page.getByText("Dictation 71", { exact: true })).toBeVisible();

  // Going down to the settings passes the end of the list.
  const limit = page.getByText("History limit", { exact: true });
  await limit.scrollIntoViewIfNeeded();
  // Two frames: an observer on the end of the list would have fired by then.
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  expect(
    await page.evaluate(() => window.historyRace.historyRequestCount()),
  ).toBe(1);
  await expect(limit).toBeInViewport();

  const showMore = page.getByRole("button", { name: "Show more" });
  await showMore.click();
  await expect
    .poll(() => page.evaluate(() => window.historyRace.historyRequestCursors()))
    .toEqual([null, 71]);
  await page.evaluate(
    (rows) => window.historyRace.resolveHistoryRequest(1, rows, false),
    [historyEntry({ id: 70, transcription_text: "Dictation 70" })],
  );
  await expect(page.getByText("Dictation 70", { exact: true })).toBeVisible();
  await expect(page.getByText("Dictation 71", { exact: true })).toBeVisible();
  await expect(showMore).toHaveCount(0);
});

test("deleting every loaded dictation shows the older ones that are left", async ({
  page,
}) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delete-refresh",
  );
  await page.waitForFunction(() => window.historyRace?.ready === true);
  await page.evaluate(
    (entry) => window.historyRace.resolveHistoryRequest(0, [entry], true),
    historyEntry({ id: 71, transcription_text: "Dictation 71" }),
  );
  await page.getByRole("button", { name: "Delete entry" }).click();
  await expect(page.getByText("Dictation 71", { exact: true })).toHaveCount(0);
  await expect
    .poll(() => page.evaluate(() => window.historyRace.historyRequestCursors()))
    .toEqual([null, null]);
  await expect(page.getByText("No transcriptions yet")).toHaveCount(0);
  await page.evaluate(
    (rows) => window.historyRace.resolveHistoryRequest(1, rows, false),
    [historyEntry({ id: 70, transcription_text: "Dictation 70" })],
  );
  await expect(page.getByText("Dictation 70", { exact: true })).toBeVisible();
});

test("says when older dictations could not be loaded, and loads them on the next click", async ({
  page,
}) => {
  await page.goto(
    "/tests/fixtures/history-settings-race.html?mode=delete-refresh",
  );
  await page.waitForFunction(() => window.historyRace?.ready === true);
  await page.evaluate(
    (entry) => window.historyRace.resolveHistoryRequest(0, [entry], true),
    historyEntry({ id: 71, transcription_text: "Dictation 71" }),
  );
  const showMore = page.getByRole("button", { name: "Show more" });
  await showMore.click();
  await page.waitForFunction(
    () => window.historyRace.historyRequestCount() === 2,
  );
  await page.evaluate(() => window.historyRace.failHistoryRequest(1));
  await expect(page.getByText("Couldn't load your history.")).toBeVisible();
  await expect(page.getByText("Dictation 71", { exact: true })).toBeVisible();

  await showMore.click();
  await expect
    .poll(() => page.evaluate(() => window.historyRace.historyRequestCursors()))
    .toEqual([null, 71, 71]);
});
