import { defineTheme } from "@astryxdesign/core/theme";
import { murmur } from "./murmur.mjs";
import { accentTokens } from "./palette.mjs";

/** Murmur with the green accent (Settings > General > Accent colour). */
export const murmurGreen = defineTheme({
  name: "murmur-green",
  extends: murmur,
  tokens: accentTokens("green"),
});

export default murmurGreen;
