import "@/lib/compat";
import ReactDOM from "react-dom/client";
import PhosphorIconProvider from "@/components/icons/PhosphorIconProvider";
import { loadLegacyStylesheetIfNeeded } from "@/lib/legacyWebKit";
import { i18nReady } from "@/i18n";
import { applyTheme, getStoredTheme } from "@/lib/utils/theme";
import {
  applyAccentColor,
  getStoredAccentColor,
} from "@/lib/utils/accentColor";
import { HistoryPicker } from "./HistoryPicker";
import "../App.css";

applyTheme(getStoredTheme());
applyAccentColor(getStoredAccentColor());
void Promise.allSettled([i18nReady, loadLegacyStylesheetIfNeeded()]).then(
  () => {
    ReactDOM.createRoot(document.getElementById("root")!).render(
      <PhosphorIconProvider>
        <HistoryPicker />
      </PhosphorIconProvider>,
    );
  },
);
