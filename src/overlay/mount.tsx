import React from "react";
import ReactDOM from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import {
  applyTheme,
  getStoredTheme,
  syncThemeFromSettings,
} from "@/lib/utils/theme";
import {
  applyAccentColor,
  getStoredAccentColor,
  syncAccentColorFromSettings,
} from "@/lib/utils/accentColor";
import type { Theme } from "@/bindings";

/** Renders `overlay` in its own webview. Each sets `data-theme` and the
 * accent on its own
 * document: last-known values before render (shared localStorage) to avoid
 * a flash, reconciled with the persisted setting in case it booted first,
 * then following live changes. */
export function mountOverlay(overlay: React.ReactNode) {
  applyTheme(getStoredTheme());
  syncThemeFromSettings();
  listen<Theme>("theme-changed", (event) => applyTheme(event.payload));
  // The accent colours the pills' main answer (Record, Open), as it does
  // the settings window's filled buttons.
  applyAccentColor(getStoredAccentColor());
  void syncAccentColorFromSettings();

  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>{overlay}</React.StrictMode>,
  );
}
