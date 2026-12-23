import "./macos-os";
import React from "react";
import ReactDOM from "react-dom/client";
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { Toaster } from "sonner";
import type { AppSettings, ShortcutBinding } from "../../src/bindings";
import { GlobalShortcutInput } from "../../src/components/settings/GlobalShortcutInput";
import { useSettingsStore } from "../../src/stores/settingsStore";
import enTranslation from "../../src/i18n/locales/en/translation.json";
import frTranslation from "../../src/i18n/locales/fr/translation.json";
import "../../src/App.css";

const binding = (id: string, name: string, keys: string): ShortcutBinding => ({
  current_binding: keys,
  default_binding: keys,
  description: name,
  id,
  name,
});

const SETTINGS: AppSettings = {
  bindings: {
    transcribe: binding("transcribe", "Transcribe", "option+space"),
    cancel: binding("cancel", "Cancel", "escape"),
    paste_last: binding("paste_last", "Paste last", "ctrl+command+v"),
    meeting_toggle: binding(
      "meeting_toggle",
      "Start or stop a meeting",
      "ctrl+option+command+m",
    ),
    // Shipped with no shortcut.
    meeting_paste_new: binding("meeting_paste_new", "Paste meeting text", ""),
  },
};

// A few keys of the French AZERTY layout: the key a US keyboard calls "m"
// types ",", and the key printed M is the one it calls ";".
const AZERTY_LABELS = { a: "q", q: "a", m: ",", ";": "m", v: "v" };

const bindings = SETTINGS.bindings;
if (!bindings) {
  throw new Error("Shortcut capture fixture is missing bindings");
}

declare global {
  interface Window {
    shortcutCapture: {
      calls: () => string[];
      emitMouseCapture: (shortcut: string) => Promise<void>;
      unmount: () => void;
    };
  }
}

const calls: string[] = [];
/** Keys another action has, as far as the backend says. */
const refusedKeys = new URLSearchParams(window.location.search).get("refused");

mockIPC(
  (command, args) => {
    if (command === "get_shortcut_registration_errors") return {};
    if (command === "get_key_labels") return AZERTY_LABELS;
    if (
      command === "suspend_all_bindings" ||
      command === "resume_all_bindings"
    ) {
      calls.push(command);
      return null;
    }
    if (command === "change_binding" || command === "reset_binding") {
      const { id, binding: keys = bindings[id]?.default_binding } = args as {
        id: string;
        binding?: string;
      };
      calls.push(
        command === "change_binding"
          ? `change_binding ${id} ${keys}`
          : `reset_binding ${id}`,
      );
      if (keys === refusedKeys) {
        return {
          success: false,
          binding: null,
          error: `Shortcut '${keys}' is already used by 'Another action'`,
        };
      }
      return {
        success: true,
        binding: { ...bindings[id], current_binding: keys },
        error: null,
      };
    }
    throw new Error(`Unexpected Tauri command: ${command}`);
  },
  { shouldMockEvents: true },
);

const ShortcutCaptureFixture: React.FC = () => (
  <main className="min-h-screen bg-background px-8 py-10 text-text">
    <Toaster />
    <section className="mx-auto flex w-[720px] flex-col gap-4">
      {Object.keys(bindings).map((id) => (
        <div key={id} data-testid={`shortcut-${id}`}>
          <GlobalShortcutInput shortcutId={id} />
        </div>
      ))}
    </section>
  </main>
);

const renderFixture = async () => {
  const lang = new URLSearchParams(window.location.search).get("lang") || "en";
  await i18n.use(initReactI18next).init({
    fallbackLng: "en",
    interpolation: { escapeValue: false },
    lng: lang,
    react: { useSuspense: false },
    resources: {
      en: { translation: enTranslation },
      fr: { translation: frTranslation },
    },
  });

  useSettingsStore.setState({
    defaultSettings: SETTINGS,
    isLoading: false,
    isUpdating: {},
    settings: SETTINGS,
  });

  const rootElement = document.getElementById("root");
  if (!rootElement)
    throw new Error("Shortcut capture fixture is missing its root");
  const root = ReactDOM.createRoot(rootElement);
  window.shortcutCapture = {
    calls: () => [...calls],
    emitMouseCapture: (shortcut) => emit("mouse-shortcut-captured", shortcut),
    unmount: () => root.unmount(),
  };
  root.render(<ShortcutCaptureFixture />);
};

void renderFixture();
