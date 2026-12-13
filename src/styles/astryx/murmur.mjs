import { defineTheme } from "@astryxdesign/core/theme";
import { neutralTheme } from "@astryxdesign/theme-neutral";
import { accentTokens } from "./palette.mjs";

/**
 * Murmur's Astryx theme: the neutral theme with Murmur's type and its default
 * pink accent. The other accents (murmur-blue.mjs...) extend it.
 *
 * After changing a source here, rebuild the committed family:
 *   bun run theme:build
 */
export const murmur = defineTheme({
  name: "murmur",
  extends: neutralTheme,
  tokens: {
    // Libre Franklin for headings, Hubot Sans for everything else. Both are
    // bundled (@fontsource-variable), so nothing is fetched at run time.
    "--font-family-heading":
      '"Libre Franklin Variable", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif',
    "--font-family-body":
      '"Hubot Sans Variable", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif',
    ...accentTokens("pink"),
  },
});

export default murmur;
