/** How long a formatter is kept: every row of a list is drawn within it, and a
 * change of the computer's time zone shows a second later. */
const LIFETIME_MS = 1000;

/**
 * The formatter of a locale, made once for a whole list. Making an `Intl`
 * formatter takes far longer than using it: one for each row was a seventh of
 * the time the history took to open.
 */
export const perLocale = <Formatter>(
  create: (locale: string) => Formatter,
): ((locale: string) => Formatter) => {
  let last: { locale: string; madeAt: number; formatter: Formatter } | null =
    null;
  return (locale) => {
    const now = performance.now();
    if (last?.locale !== locale || now - last.madeAt > LIFETIME_MS) {
      last = { locale, madeAt: now, formatter: create(locale) };
    }
    return last.formatter;
  };
};
