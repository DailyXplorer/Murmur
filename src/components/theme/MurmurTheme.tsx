import React, { useEffect, useState, useSyncExternalStore } from "react";
import { Theme } from "@astryxdesign/core/theme";
import { InternationalizationProvider } from "@astryxdesign/core/i18n";
import { useTranslation } from "react-i18next";
import type { AccentColor, Theme as ThemeMode } from "@/bindings";
import {
  murmurBlueTheme,
  murmurGreenTheme,
  murmurOrangeTheme,
  murmurRedTheme,
  murmurTheme,
  murmurYellowTheme,
} from "@/styles/astryx/murmur-family";
import { isAccentColor } from "@/lib/utils/accentColor";

// Built members: their CSS is already loaded by App.css, so switching accent
// only changes `data-astryx-theme` and injects nothing.
const THEMES: Record<AccentColor, typeof murmurTheme> = {
  pink: murmurTheme,
  blue: murmurBlueTheme,
  green: murmurGreenTheme,
  yellow: murmurYellowTheme,
  orange: murmurOrangeTheme,
  red: murmurRedTheme,
};

/*
 * The mode and the accent live on <html> as `data-theme` and
 * `data-accent-color`: `applyTheme` and `applyAccentColor` write them before
 * the first render (no flash), and tests set them directly. The root Theme
 * follows those attributes rather than a React state, so every writer agrees.
 */
const subscribe = (onChange: () => void) => {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-accent-color"],
  });
  return () => observer.disconnect();
};

const readMode = (): ThemeMode => {
  const mode = document.documentElement.dataset.theme;
  return mode === "light" || mode === "dark" ? mode : "system";
};

const readAccent = (): AccentColor => {
  const accent = document.documentElement.dataset.accentColor;
  return isAccentColor(accent) ? accent : "pink";
};

type Messages = React.ComponentProps<
  typeof InternationalizationProvider
>["messages"];

/* Astryx's own strings (a token's "Remove", a dialog's "Close", a loading
   announcement) in the app's language. Keyed by Murmur's language codes,
   which Astryx resolves down to these catalogs (`fr` finds `fr-FR`'s
   messages as `fr`); English is built in. Each catalog is about 22 KB, so
   only the app's language is loaded, as Murmur's own locales are. */
const ASTRYX_CATALOGS: Record<string, () => Promise<{ default: unknown }>> = {
  de: () => import("@astryxdesign/core/locales/de-DE.generated.js"),
  es: () => import("@astryxdesign/core/locales/es-ES.generated.js"),
  fr: () => import("@astryxdesign/core/locales/fr-FR.generated.js"),
  it: () => import("@astryxdesign/core/locales/it-IT.generated.js"),
  pt: () => import("@astryxdesign/core/locales/pt-PT.generated.js"),
};

/** The Astryx catalog of `language`, English (built in) until it loads or
 * when Astryx has none. */
const useAstryxMessages = (language: string): Messages => {
  const [loaded, setLoaded] = useState<Messages>(undefined);
  useEffect(() => {
    const load = ASTRYX_CATALOGS[language];
    if (load == null) return;
    let current = true;
    load().then(
      (catalog) => {
        if (current) {
          setLoaded({ [language]: catalog.default } as Messages);
        }
      },
      // A catalog that fails to load leaves Astryx's English strings.
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [language]);
  return loaded;
};

/** The root Astryx `Theme` of a Murmur window, in the app's language. */
export const MurmurTheme: React.FC<{ children: React.ReactNode }> = ({
  children,
}) => {
  const mode = useSyncExternalStore(subscribe, readMode);
  const accent = useSyncExternalStore(subscribe, readAccent);
  const { i18n } = useTranslation();
  const language = (i18n.resolvedLanguage ?? i18n.language ?? "en").split(
    "-",
  )[0];
  const messages = useAstryxMessages(language);
  return (
    <InternationalizationProvider locale={language} messages={messages}>
      <Theme theme={THEMES[accent]} mode={mode}>
        {children}
      </Theme>
    </InternationalizationProvider>
  );
};
