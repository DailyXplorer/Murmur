import { defineTheme } from "@astryxdesign/core/theme";
import { murmur } from "./murmur.mjs";
import { accentTokens } from "./palette.mjs";

/** Murmur with the blue accent (Settings > General > Accent colour). */
export const murmurBlue = defineTheme({
  name: "murmur-blue",
  extends: murmur,
  tokens: accentTokens("blue"),
});

export default murmurBlue;
