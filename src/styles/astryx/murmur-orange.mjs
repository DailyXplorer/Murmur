import { defineTheme } from "@astryxdesign/core/theme";
import { murmur } from "./murmur.mjs";
import { accentTokens } from "./palette.mjs";

/** Murmur with the orange accent (Settings > General > Accent colour). */
export const murmurOrange = defineTheme({
  name: "murmur-orange",
  extends: murmur,
  tokens: accentTokens("orange"),
});

export default murmurOrange;
