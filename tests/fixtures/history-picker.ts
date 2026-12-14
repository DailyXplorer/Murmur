import type { HistoryEntry } from "../../src/bindings";
import { mockIPC } from "@tauri-apps/api/mocks";

const params = new URLSearchParams(location.search);
const platform = params.get("platform") ?? "macos";
Object.assign(window, { __TAURI_OS_PLUGIN_INTERNALS__: { platform } });

const texts = [
  "La présentation est prête pour la réunion de demain.",
  "Merci pour votre retour. Je vous envoie la nouvelle version.",
  "Est-ce que la livraison est prévue pour jeudi ?",
  "Le rendez-vous est confirmé pour vendredi à 14 h.",
  "Regrouper les exemples dans un seul document.",
  "Bien reçu, je regarde ça cet après-midi.",
  "Le compte rendu est disponible dans le dossier partagé.",
  "Pense à réserver la grande salle pour l’atelier.",
];
const entries: HistoryEntry[] = Array.from({ length: 50 }, (_, i) => ({
  id: 50 - i,
  file_name: "sample-" + i + ".wav",
  title: "Dictée " + (50 - i),
  cleanup: i === 1 ? "cleaned" : null,
  engine: "cloud",
  fallback_reason: null,
  version_count: 0,
  timestamp: 1762268400 - i * 300,
  saved: i === 1,
  transcription_text: texts[i] ?? "Dictée " + (50 - i),
  raw_text:
    i === 1
      ? "Merci euh pour votre retour je vous envoie la nouvelle version"
      : null,
}));
mockIPC((command, args) => {
  if (command === "get_app_settings")
    return { app_language: params.get("lang") ?? "en" };
  if (command === "get_history_entries") {
    const { cursor, limit } = args as { cursor: number | null; limit: number };
    if (cursor !== null || limit !== 50) throw Error("Wrong history page");
    return { entries, has_more: true };
  }
  if (command === "search_history") {
    const { query } = args as { query: string };
    const matches = entries
      .filter((row) => row.transcription_text.includes(query))
      .map((entry) => ({ entry, ranges: [] }));
    if (query === "Merci") {
      // The test releases the slow response after the next search finishes.
      return new Promise((resolve) => {
        document.documentElement.dataset.waiting = query;
        window.addEventListener("finish-search", () => resolve(matches), {
          once: true,
        });
      });
    }
    return matches;
  }
  if (command === "finish_history_pick") {
    document.documentElement.dataset.result = JSON.stringify(args);
    return null;
  }
  throw Error("Unexpected command " + command);
});
void import("../../src/history-picker/main");
