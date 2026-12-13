/*
 * Swaps the main stylesheet for its copy lowered for an older WebKit
 * (scripts/legacy-webkit-css.ts) where the Astryx theme CSS cannot apply.
 *
 * The main sheet needs `@scope` (Safari 17.4) and `light-dark()` (Safari
 * 17.5); macOS 10.15 to 13 can run an older WebKit. Without them every accent
 * becomes Astryx's default blue and the theme colours are invalid. Only the
 * build writes the copy; a dev server has no `main-*.css` link and nothing
 * changes.
 */

/** The file `legacyWebKitCss` in vite.config.ts writes beside the main one. */
const LEGACY_STYLESHEET = "legacy-webkit.css";

/** Whether this WebKit lacks what the main stylesheet is built for. */
export const needsLegacyStylesheet = (): boolean =>
  typeof (globalThis as { CSSScopeRule?: unknown }).CSSScopeRule ===
    "undefined" ||
  typeof CSS === "undefined" ||
  typeof CSS.supports !== "function" ||
  !CSS.supports("color", "light-dark(#000, #fff)");

/**
 * Loads the legacy stylesheet in place of the main one when this WebKit
 * needs it. Await it before the first render: the main sheet is removed only
 * once the copy has loaded, so the page is never unstyled, and a copy that
 * fails to load leaves the main sheet, the best this WebKit can get.
 */
export const loadLegacyStylesheetIfNeeded = async (): Promise<void> => {
  if (!needsLegacyStylesheet()) return;
  const main = document.querySelector<HTMLLinkElement>(
    'link[rel="stylesheet"][href*="/main-"][href$=".css"]',
  );
  if (main == null) return;
  const legacy = document.createElement("link");
  legacy.rel = "stylesheet";
  legacy.href = new URL(LEGACY_STYLESHEET, main.href).href;
  const loaded = await new Promise<boolean>((resolve) => {
    legacy.onload = () => resolve(true);
    legacy.onerror = () => resolve(false);
    main.after(legacy);
  });
  if (loaded) main.remove();
  else legacy.remove();
};
