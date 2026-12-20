import { expect, test } from "@playwright/test";
import { MIN_WINDOW } from "./windowSizes";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const repositoryRoot = fileURLToPath(new URL("../", import.meta.url));

const readSource = (path: string) =>
  readFile(`${repositoryRoot}${path}`, "utf8");

test.describe("settings information architecture", () => {
  test("About contains project information instead of preferences", async () => {
    const source = await readSource(
      "src/components/settings/about/AboutSettings.tsx",
    );

    expect(source).toContain("settings.about.version.title");
    expect(source).toContain("settings.about.supportDevelopment.title");
    expect(source).toContain("settings.about.sourceCode.title");
    expect(source).not.toMatch(
      /AppLanguageSelector|ThemeSelector|AccentColorSelector|ShowWhatsNewOnUpdate|AppDataDirectory|LogDirectory/,
    );
  });

  test("each preference is composed by the page that owns it", async () => {
    const [general, transcription, history, advanced] = await Promise.all([
      readSource("src/components/settings/general/GeneralSettings.tsx"),
      readSource(
        "src/components/settings/transcription/TranscriptionSettings.tsx",
      ),
      readSource("src/components/settings/history/HistorySettings.tsx"),
      readSource("src/components/settings/advanced/AdvancedSettings.tsx"),
    ]);

    expect(general).toMatch(
      /<AppLanguageSelector[\s\S]*<ThemeSelector[\s\S]*<AccentColorSelector/,
    );
    expect(transcription).toMatch(
      /<AiCleanup[\s\S]*<WindowNames[\s\S]*<WhisperMode[\s\S]*<CustomWords[\s\S]*<LeadingSpace[\s\S]*<AppendTrailingSpace/,
    );
    expect(transcription).toMatch(
      /<PasteMethodSetting[\s\S]*<ClipboardHandlingSetting[\s\S]*<AutoSubmit/,
    );
    expect(history).toMatch(
      /<HistoryLimit[\s\S]*<RecordingRetentionPeriodSelector/,
    );
    expect(advanced).toMatch(/<UpdateChecksToggle[\s\S]*<ShowWhatsNewOnUpdate/);
    expect(advanced).toMatch(/<AppDataDirectory[\s\S]*<LogDirectory/);
  });

  test("sidebar order follows the main workflow and uses buttons", async () => {
    const source = await readSource("src/components/Sidebar.tsx");
    const general = source.indexOf('"general"');
    const transcription = source.indexOf('"transcription"', general);
    const history = source.indexOf('"history"', transcription);
    const advanced = source.indexOf('"advanced"', history);
    const about = source.indexOf('"about"', advanced);

    expect(general).toBeGreaterThan(-1);
    expect(transcription).toBeGreaterThan(general);
    expect(history).toBeGreaterThan(transcription);
    expect(advanced).toBeGreaterThan(history);
    expect(about).toBeGreaterThan(advanced);
    // Astryx's SideNavItem renders a button and sets aria-current="page"
    // on the selected one (tests/settings-control-sizes checks the DOM).
    expect(source).toContain("<SideNavItem");
    expect(source).toContain("isSelected={activeSection === sectionId}");
    expect(source).not.toMatch(/<div[^>]*onClick=/);
  });

  for (const [pageName, field, target] of [
    ["History", "Search dictations", "History limit"],
    ["Meetings", "Search meetings", "Meeting shortcut"],
  ] as const) {
    test(`${pageName} prioritizes search and links directly to preferences`, async ({
      page,
    }) => {
      await page.setViewportSize(MIN_WINDOW);
      await page.goto("/tests/fixtures/settings-pages.html");
      await page
        .getByRole("navigation")
        .getByRole("button", { name: pageName, exact: true })
        .click();
      const main = page.getByRole("main", { name: pageName });
      const preference = main.getByRole("heading", {
        name: target,
        exact: true,
      });
      await expect(main.getByPlaceholder(field)).toBeInViewport();
      const searchBox = await main.getByPlaceholder(field).boundingBox();
      const preferenceBox = await preference.boundingBox();
      expect(preferenceBox!.y).toBeGreaterThan(
        searchBox!.y + searchBox!.height,
      );
      await main
        .getByRole("button", { name: "Preferences", exact: true })
        .click();
      await expect(preference).toBeInViewport();
      await page.keyboard.press("Tab");
      await expect(preference.locator("..").getByRole("button")).toBeFocused();
    });
  }
});
