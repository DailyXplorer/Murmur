// First: it installs the shims that Astryx calls while its modules load.
import "./lib/compat";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import PhosphorIconProvider from "./components/icons/PhosphorIconProvider";
import { i18nReady } from "./i18n";
import { loadLegacyStylesheetIfNeeded } from "./lib/legacyWebKit";
import {
  applyTheme,
  getStoredTheme,
  syncThemeFromSettings,
} from "./lib/utils/theme";
import {
  applyAccentColor,
  getStoredAccentColor,
  syncAccentColorFromSettings,
} from "./lib/utils/accentColor";

// Apply the last-known theme synchronously before render to avoid a flash of
// the wrong palette, then reconcile with the persisted setting once it loads.
applyTheme(getStoredTheme());
syncThemeFromSettings();
applyAccentColor(getStoredAccentColor());
syncAccentColorFromSettings();

const render = () =>
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <PhosphorIconProvider>
        <App />
      </PhosphorIconProvider>
    </React.StrictMode>,
  );

// A language that failed to load still leaves English to render with, and a
// legacy stylesheet that failed to load leaves the main one.
const ready = (promise: Promise<unknown>) => promise.catch(() => undefined);
void Promise.all([
  ready(i18nReady),
  ready(loadLegacyStylesheetIfNeeded()),
]).then(render);
