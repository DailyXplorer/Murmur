import { expect, test, type Page } from "@playwright/test";

const LABEL = "Voice commands";
const DESCRIPTION =
  'Run short standalone phrases like "scroll down" or "go back" on the frontmost app instead of pasting them. English and French only; commands are not saved to History.';

const openTranscription = async (
  page: Page,
  { query = "", title = "Transcription" } = {},
) => {
  await page.goto(`/tests/fixtures/settings-pages.html?${query}`);
  await page
    .getByRole("navigation")
    .getByRole("button", { name: title, exact: true })
    .click();
};

const toggle = (page: Page) =>
  page.getByRole("checkbox", { name: LABEL, exact: true });

test("voice commands are off by default under Output with their explanation in a tooltip", async ({
  page,
}) => {
  await openTranscription(page);
  await expect(toggle(page)).not.toBeChecked();
  await expect(toggle(page)).toBeEnabled();

  const headings = await page
    .getByRole("heading", { level: 3 })
    .allTextContents();
  const autoSubmitIndex = headings.indexOf("Auto submit");
  expect(autoSubmitIndex).toBeGreaterThan(-1);
  expect(headings[autoSubmitIndex + 1]).toBe(LABEL);

  await expect(page.getByText(DESCRIPTION, { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: DESCRIPTION, exact: true }).hover();
  await expect(page.getByRole("tooltip")).toHaveText(DESCRIPTION);
});

test("the switch saves both choices through the voice-commands command", async ({
  page,
}) => {
  await openTranscription(page);
  await toggle(page).check({ force: true });
  await expect(toggle(page)).toBeChecked();
  await expect(toggle(page)).toBeEnabled();
  await toggle(page).uncheck({ force: true });
  await expect(toggle(page)).not.toBeChecked();

  await expect
    .poll(() =>
      page.evaluate(() =>
        window.settingsPages.calls
          .filter(
            (call) => call.command === "change_voice_commands_enabled_setting",
          )
          .map((call) => call.args),
      ),
    )
    .toEqual([{ enabled: true }, { enabled: false }]);
  expect(
    await page.evaluate(() => window.settingsPages.unhandledCommands),
  ).toEqual([]);
});

test("a saved on choice stays on when transcription settings reopen", async ({
  page,
}) => {
  await openTranscription(page, { query: "voiceCommands=1" });
  await expect(toggle(page)).toBeChecked();
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "General", exact: true })
    .click();
  await page
    .getByRole("navigation")
    .getByRole("button", { name: "Transcription", exact: true })
    .click();
  await expect(toggle(page)).toBeChecked();
});

test("voice commands are available without AI cleanup or a ChatGPT account", async ({
  page,
}) => {
  await openTranscription(page, { query: "cleanup=off&account=none" });
  await expect(toggle(page)).not.toBeChecked();
  await expect(toggle(page)).toBeEnabled();
});

for (const { language, title, label, description } of [
  {
    language: "en",
    title: "Transcription",
    label: LABEL,
    description: DESCRIPTION,
  },
  {
    language: "fr",
    title: "Transcription",
    label: "Commandes vocales",
    description:
      "Exécute des phrases courtes isolées comme « défiler vers le bas » ou « revenir en arrière » dans l’application au premier plan au lieu de les coller. En anglais et en français uniquement ; non enregistrées dans l’historique.",
  },
  {
    language: "de",
    title: "Transkription",
    label: "Sprachbefehle",
    description:
      "Führt kurze einzelne Befehle wie „scroll down“ oder „go back“ in der vordersten App aus, statt sie einzufügen. Nur auf Englisch und Französisch; Befehle werden nicht im Verlauf gespeichert.",
  },
  {
    language: "es",
    title: "Transcripción",
    label: "Comandos de voz",
    description:
      "Ejecuta frases cortas aisladas como «scroll down» o «go back» en la aplicación en primer plano en lugar de pegarlas. Solo en inglés y francés; los comandos no se guardan en el historial.",
  },
  {
    language: "it",
    title: "Trascrizione",
    label: "Comandi vocali",
    description:
      "Esegue brevi frasi isolate come «scroll down» o «go back» nell'app in primo piano invece di incollarle. Solo in inglese e francese; i comandi non vengono salvati nella cronologia.",
  },
  {
    language: "pt",
    title: "Transcrição",
    label: "Comandos de voz",
    description:
      'Executa frases curtas isoladas como "scroll down" ou "go back" no app em primeiro plano em vez de colá-las. Apenas em inglês e francês; os comandos não são salvos no histórico.',
  },
]) {
  test(`voice commands are translated in ${language}`, async ({ page }) => {
    await openTranscription(page, { query: `lang=${language}`, title });
    await expect(
      page.getByRole("checkbox", { name: label, exact: true }),
    ).not.toBeChecked();
    await page.getByRole("button", { name: description, exact: true }).hover();
    await expect(page.getByRole("tooltip")).toHaveText(description);
  });
}
