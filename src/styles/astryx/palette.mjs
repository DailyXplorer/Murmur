/**
 * Murmur's accent colours, shared by the Astryx theme sources beside this
 * file. Each is [light, dark].
 *
 * fill: filled surfaces (primary buttons, switches, sliders, selection).
 * onFill: text and icons on `fill`. The accents are pastel, so the ink is
 *   dark in both modes; white on pastel pink would not be readable.
 * text: the accent as text, links and focus rings: at least 4.7:1 on the
 *   Astryx page and card, and on the accent tint (`--color-accent-muted`)
 *   that marks a selection (tests/accent-contrast.spec.ts).
 */
const DARK_INK = "#0f0f0f";

export const ACCENTS = {
  pink: {
    fill: ["#faa2ca", "#f28cbb"],
    onFill: [DARK_INK, DARK_INK],
    text: ["#83556a", "#f399c3"],
  },
  blue: {
    fill: ["#9cc7ff", "#80b4f4"],
    onFill: [DARK_INK, DARK_INK],
    text: ["#516682", "#8abaf5"],
  },
  // The Murmur website's neon on deep green, as on the site's buttons.
  green: {
    fill: ["#6bff86", "#6bff86"],
    onFill: ["#03201d", "#03201d"],
    text: ["#32743e", "#6bff86"],
  },
  yellow: {
    fill: ["#f2d66b", "#e4c54f"],
    onFill: [DARK_INK, DARK_INK],
    text: ["#736735", "#e4c54f"],
  },
  orange: {
    fill: ["#f9bc82", "#f4a964"],
    onFill: [DARK_INK, DARK_INK],
    text: ["#7d5f42", "#f4a964"],
  },
  red: {
    fill: ["#f6a0a3", "#f28c91"],
    onFill: [DARK_INK, DARK_INK],
    text: ["#835657", "#f39ca0"],
  },
};

/** The accent tokens of one colour. */
export const accentTokens = (name) => {
  const { fill, onFill, text } = ACCENTS[name];
  return {
    "--color-accent": fill,
    "--color-on-accent": onFill,
    // A tint of the fill over whatever is behind it: selection and hover.
    "--color-accent-muted": [
      `color-mix(in srgb, ${fill[0]} 24%, transparent)`,
      `color-mix(in srgb, ${fill[1]} 22%, transparent)`,
    ],
    "--color-text-accent": text,
    "--color-icon-accent": text,
    "--focus-outline-color": text,
  };
};
