import { defineTheme } from "@astryxdesign/core/theme";
import { murmur } from "./murmur.mjs";
import { accentTokens } from "./palette.mjs";

/** Murmur with the red accent (Settings > General > Accent colour). */
export const murmurRed = defineTheme({
  name: "murmur-red",
  extends: murmur,
  tokens: accentTokens("red"),
});

export default murmurRed;
