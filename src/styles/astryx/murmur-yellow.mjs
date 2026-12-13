import { defineTheme } from "@astryxdesign/core/theme";
import { murmur } from "./murmur.mjs";
import { accentTokens } from "./palette.mjs";

/** Murmur with the yellow accent (Settings > General > Accent colour). */
export const murmurYellow = defineTheme({
  name: "murmur-yellow",
  extends: murmur,
  tokens: accentTokens("yellow"),
});

export default murmurYellow;
